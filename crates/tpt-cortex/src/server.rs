// SPDX-License-Identifier: MIT OR Apache-2.0
//! HTTP and WebSocket front end: `/health`, `/mesh` (signaling), and the PWA
//! static files.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::header::{CONNECTION, UPGRADE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Message, Role, WebSocketConfig};
use tokio_tungstenite::WebSocketStream;

use crate::auth::{encode_hex, new_nonce, Authenticator};
use crate::protocol::{
    encode_server, parse_client, ClientMsg, ProtocolError, ServerMsg, MAX_MESSAGE_BYTES,
};
use crate::registry::{RegisterError, Registry, RelayError, OUTBOX_DEPTH};
use crate::static_files;

/// How long a new connection may take to send its `register` message.
pub const REGISTER_TIMEOUT: Duration = Duration::from_secs(10);
/// Default cap on client messages per second, per connection.
pub const DEFAULT_MAX_MSGS_PER_SEC: u32 = 50;
/// Cap on WebSocket connections that have not registered yet. Each one holds a
/// task and a socket until it registers or times out, so an unauthenticated
/// client could otherwise exhaust them. Extra upgrades get HTTP 503.
pub const MAX_PRE_AUTH_CONNECTIONS: usize = 64;

pub struct AppState {
    pub registry: Registry,
    /// `None` only when started with `--insecure-no-auth`.
    pub auth: Option<Authenticator>,
    pub static_dir: Option<PathBuf>,
    pub started: Instant,
    pub max_msgs_per_sec: u32,
    /// Slots for connections that have not registered yet. A slot is held from
    /// the WebSocket upgrade until `register` succeeds or the session ends.
    pub pre_auth: Arc<Semaphore>,
}

type Body = Full<Bytes>;

/// Accept connections until the listener fails.
pub async fn serve(listener: TcpListener, state: Arc<AppState>) -> std::io::Result<()> {
    loop {
        let (stream, addr) = listener.accept().await?;
        tracing::debug!(%addr, "connection accepted");
        let st = state.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req| handle(req, st.clone()));
            if let Err(e) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), svc)
                .with_upgrades()
                .await
            {
                tracing::debug!(%addr, "connection closed: {e}");
            }
        });
    }
}

async fn handle(req: Request<Incoming>, st: Arc<AppState>) -> Result<Response<Body>, Infallible> {
    if req.method() != Method::GET {
        return Ok(text(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"));
    }
    let response = match req.uri().path() {
        "/health" => health(&st),
        "/mesh" => websocket_upgrade(req, st),
        path => {
            let path = path.to_string();
            static_response(&st, &path).await
        }
    };
    Ok(response)
}

fn health(st: &AppState) -> Response<Body> {
    let body = json!({
        "status": "ok",
        "peers": st.registry.len(),
        "uptime_secs": st.started.elapsed().as_secs(),
    });
    respond(
        StatusCode::OK,
        "application/json",
        body.to_string().into_bytes(),
    )
}

async fn static_response(st: &AppState, path: &str) -> Response<Body> {
    let Some(root) = &st.static_dir else {
        return text(StatusCode::NOT_FOUND, "not found");
    };
    match static_files::resolve(root, path) {
        Some(file) => match tokio::fs::read(&file).await {
            Ok(bytes) => respond(StatusCode::OK, static_files::content_type(&file), bytes),
            Err(_) => text(StatusCode::NOT_FOUND, "not found"),
        },
        None => text(StatusCode::NOT_FOUND, "not found"),
    }
}

fn websocket_upgrade(req: Request<Incoming>, st: Arc<AppState>) -> Response<Body> {
    let wants_ws = req
        .headers()
        .get(UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let key = req
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let Some(key) = key.filter(|_| wants_ws) else {
        return text(StatusCode::BAD_REQUEST, "expected a websocket upgrade");
    };
    let accept = derive_accept_key(key.as_bytes());

    let permit = match st.pre_auth.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            tracing::warn!("refusing websocket: too many unregistered connections");
            return text(
                StatusCode::SERVICE_UNAVAILABLE,
                "too many unregistered connections, retry later",
            );
        }
    };

    tokio::spawn(async move {
        match hyper::upgrade::on(req).await {
            Ok(upgraded) => {
                let config = WebSocketConfig::default()
                    .max_message_size(Some(MAX_MESSAGE_BYTES))
                    .max_frame_size(Some(MAX_MESSAGE_BYTES));
                let ws = WebSocketStream::from_raw_socket(
                    TokioIo::new(upgraded),
                    Role::Server,
                    Some(config),
                )
                .await;
                run_session(ws, st, permit).await;
            }
            Err(e) => tracing::debug!("upgrade failed: {e}"),
        }
    });

    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(UPGRADE, "websocket")
        .header(CONNECTION, "Upgrade")
        .header("sec-websocket-accept", accept)
        .body(Full::new(Bytes::new()))
        .unwrap_or_else(|_| text(StatusCode::INTERNAL_SERVER_ERROR, "internal"))
}

/// One signaling connection, from `register` to close.
pub async fn run_session<S>(
    ws: WebSocketStream<S>,
    st: Arc<AppState>,
    pre_auth: OwnedSemaphorePermit,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut stream) = ws.split();

    // Challenge first, before reading anything. The nonce is fresh for this
    // connection, is used only for this connection's register, and is then
    // discarded. A token captured on another connection cannot match it.
    let Ok(nonce) = new_nonce() else {
        tracing::error!("no random bytes for a registration challenge");
        return;
    };
    let challenge = ServerMsg::Challenge {
        nonce: encode_hex(&nonce),
    };
    if sink
        .send(Message::Text(encode_server(&challenge).into()))
        .await
        .is_err()
    {
        return;
    }

    // The first message must be a valid register, within the timeout. The
    // timeout starts after the challenge is sent.
    let first = match tokio::time::timeout(REGISTER_TIMEOUT, next_text(&mut stream)).await {
        Ok(Some(text)) => text,
        _ => return,
    };
    let peer_id = match parse_client(&first) {
        Ok(ClientMsg::Register { peer_id, token }) => {
            let authorized = match &st.auth {
                Some(auth) => auth.verify(&peer_id, &nonce, &token),
                None => true,
            };
            if !authorized {
                tracing::warn!(peer = %peer_id, "registration refused: bad token");
                let _ = sink
                    .send(Message::Text(error_text("authentication failed").into()))
                    .await;
                return;
            }
            peer_id
        }
        Ok(_) => {
            let _ = sink
                .send(Message::Text(error_text("register first").into()))
                .await;
            return;
        }
        Err(e) => {
            let _ = sink
                .send(Message::Text(error_text(&e.to_string()).into()))
                .await;
            return;
        }
    };

    let (tx, rx) = mpsc::channel::<ServerMsg>(OUTBOX_DEPTH);
    let (session, peers) = match st.registry.register(&peer_id, tx.clone()) {
        Ok(found) => found,
        Err(RegisterError::Full) => {
            let _ = sink
                .send(Message::Text(error_text("server is full").into()))
                .await;
            return;
        }
    };
    // Registered: this connection no longer counts against the pre-auth cap.
    drop(pre_auth);
    tracing::info!(peer = %peer_id, online = st.registry.len(), "peer registered");
    let _ = tx.try_send(ServerMsg::Registered {
        peer_id: peer_id.clone(),
        peers,
    });

    // Everything to this client goes through one writer, so frames stay ordered.
    let writer = tokio::spawn(write_loop(sink, rx));

    let mut window_start = Instant::now();
    let mut window_count = 0u32;
    while let Some(msg) = next_message(&mut stream).await {
        let text = match msg {
            Message::Text(text) => text,
            Message::Close(_) => break,
            _ => continue,
        };

        if window_start.elapsed() >= Duration::from_secs(1) {
            window_start = Instant::now();
            window_count = 0;
        }
        window_count += 1;
        if window_count > st.max_msgs_per_sec {
            let _ = tx.try_send(ServerMsg::Error {
                message: "rate limit exceeded".into(),
            });
            tracing::warn!(peer = %peer_id, "closing: rate limit");
            break;
        }

        match parse_client(&text) {
            Ok(ClientMsg::Signal { to, payload }) => {
                match st.registry.relay(&peer_id, &to, payload) {
                    Ok(()) => {}
                    Err(RelayError::Offline) => reply_error(&tx, "peer offline"),
                    Err(RelayError::Busy) => reply_error(&tx, "peer busy, retry"),
                }
            }
            Ok(ClientMsg::Register { .. }) => reply_error(&tx, "already registered"),
            Err(ProtocolError::TooLarge) => {
                reply_error(&tx, "message too large");
                break;
            }
            Err(e) => reply_error(&tx, &e.to_string()),
        }
    }

    st.registry.unregister(&peer_id, session);
    tracing::info!(peer = %peer_id, "peer left");
    // Drop our sender so the writer drains what is queued (such as a final
    // error message) and then closes. Aborting here could lose that message.
    drop(tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

fn reply_error(tx: &mpsc::Sender<ServerMsg>, message: &str) {
    let _ = tx.try_send(ServerMsg::Error {
        message: message.to_string(),
    });
}

fn error_text(message: &str) -> String {
    encode_server(&ServerMsg::Error {
        message: message.to_string(),
    })
}

async fn write_loop<S>(
    mut sink: futures_util::stream::SplitSink<WebSocketStream<S>, Message>,
    mut rx: mpsc::Receiver<ServerMsg>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    while let Some(msg) = rx.recv().await {
        if sink
            .send(Message::Text(encode_server(&msg).into()))
            .await
            .is_err()
        {
            break;
        }
    }
    let _ = sink.close().await;
}

/// Next text frame, skipping pings and binary frames. `None` on close or error.
async fn next_text<S>(
    stream: &mut futures_util::stream::SplitStream<WebSocketStream<S>>,
) -> Option<String>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    loop {
        match next_message(stream).await? {
            Message::Text(text) => return Some(text.to_string()),
            Message::Close(_) => return None,
            _ => continue,
        }
    }
}

async fn next_message<S>(
    stream: &mut futures_util::stream::SplitStream<WebSocketStream<S>>,
) -> Option<Message>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    stream.next().await?.ok()
}

fn respond(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", content_type)
        .header("cache-control", "no-cache")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

fn text(status: StatusCode, message: &str) -> Response<Body> {
    respond(
        status,
        "text/plain; charset=utf-8",
        message.as_bytes().to_vec(),
    )
}
