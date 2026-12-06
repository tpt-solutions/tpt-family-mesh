// SPDX-License-Identifier: MIT OR Apache-2.0
//! End-to-end tests against a running tpt-cortex server on a random local port.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tpt_cortex::auth::Authenticator;
use tpt_cortex::registry::Registry;
use tokio::sync::Semaphore;
use tpt_cortex::server::{serve, AppState, MAX_PRE_AUTH_CONNECTIONS};

const KEY: [u8; 32] = [7; 32];
type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn start(
    max_msgs_per_sec: u32,
    static_dir: Option<std::path::PathBuf>,
) -> std::net::SocketAddr {
    start_with_pre_auth(max_msgs_per_sec, static_dir, MAX_PRE_AUTH_CONNECTIONS).await
}

async fn start_with_pre_auth(
    max_msgs_per_sec: u32,
    static_dir: Option<std::path::PathBuf>,
    pre_auth_slots: usize,
) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(AppState {
        registry: Registry::new(16),
        auth: Some(Authenticator::new(KEY.to_vec()).unwrap()),
        static_dir,
        started: Instant::now(),
        max_msgs_per_sec,
        pre_auth: Arc::new(Semaphore::new(pre_auth_slots)),
    });
    tokio::spawn(serve(listener, state));
    addr
}

fn token(peer: &str) -> String {
    Authenticator::new(KEY.to_vec()).unwrap().token_for(peer)
}

async fn connect(addr: std::net::SocketAddr) -> Ws {
    let (ws, _) = connect_async(format!("ws://{addr}/mesh")).await.unwrap();
    ws
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// Next JSON text frame, or panic after 5 s.
async fn recv(ws: &mut Ws) -> Value {
    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("timed out waiting for a message")
        .expect("socket closed")
        .expect("socket error");
    match msg {
        Message::Text(t) => serde_json::from_str(&t).unwrap(),
        other => panic!("expected text, got {other:?}"),
    }
}

async fn register(addr: std::net::SocketAddr, peer: &str) -> Ws {
    let mut ws = connect(addr).await;
    send(
        &mut ws,
        json!({"type":"register","peer_id":peer,"token":token(peer)}),
    )
    .await;
    let reply = recv(&mut ws).await;
    assert_eq!(reply["type"], "registered", "{reply}");
    ws
}

async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn health_reports_status_and_peer_count() {
    let addr = start(50, None).await;
    let _alice = register(addr, "alice").await;
    let resp = http_get(addr, "/health").await;
    assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
    assert!(resp.contains(r#""status":"ok""#), "{resp}");
    assert!(resp.contains(r#""peers":1"#), "{resp}");
}

#[tokio::test]
async fn two_peers_see_each_other_and_relay_signals() {
    let addr = start(50, None).await;
    let mut alice = register(addr, "alice").await;
    let mut bob = register(addr, "bob").await;

    // Alice learns about Bob when he joins.
    let update = recv(&mut alice).await;
    assert_eq!(update, json!({"type":"peers","peers":["bob"]}));

    // Alice sends an SDP offer. Bob gets it, with `from` set by the server.
    let sdp = json!({"sdp":"v=0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"});
    send(
        &mut alice,
        json!({"type":"signal","to":"bob","payload":sdp}),
    )
    .await;
    let got = recv(&mut bob).await;
    assert_eq!(got["type"], "signal");
    assert_eq!(got["from"], "alice");
    assert_eq!(got["payload"], sdp);
}

#[tokio::test]
async fn wrong_token_is_refused() {
    let addr = start(50, None).await;
    let mut ws = connect(addr).await;
    send(
        &mut ws,
        json!({"type":"register","peer_id":"mallory","token":"00"}),
    )
    .await;
    let reply = recv(&mut ws).await;
    assert_eq!(
        reply,
        json!({"type":"error","message":"authentication failed"})
    );
}

#[tokio::test]
async fn token_for_another_peer_is_refused() {
    let addr = start(50, None).await;
    let mut ws = connect(addr).await;
    // Alice's token presented as Bob's id.
    send(
        &mut ws,
        json!({"type":"register","peer_id":"bob","token":token("alice")}),
    )
    .await;
    assert_eq!(recv(&mut ws).await["type"], "error");
}

#[tokio::test]
async fn signal_before_register_is_refused() {
    let addr = start(50, None).await;
    let mut ws = connect(addr).await;
    send(&mut ws, json!({"type":"signal","to":"bob","payload":{}})).await;
    assert_eq!(
        recv(&mut ws).await,
        json!({"type":"error","message":"register first"})
    );
}

#[tokio::test]
async fn reconnecting_device_replaces_its_old_connection() {
    let addr = start(50, None).await;
    let mut first = register(addr, "alice").await;
    // Same device, new connection (for example after a network drop).
    let _second = register(addr, "alice").await;
    // The old connection is told why, and then closed.
    let told = recv(&mut first).await;
    assert_eq!(told["type"], "error");
    assert!(told["message"].as_str().unwrap().contains("replaced"), "{told}");
}

#[tokio::test]
async fn signal_to_offline_peer_reports_error() {
    let addr = start(50, None).await;
    let mut alice = register(addr, "alice").await;
    send(
        &mut alice,
        json!({"type":"signal","to":"ghost","payload":{}}),
    )
    .await;
    assert_eq!(recv(&mut alice).await["message"], "peer offline");
}

#[tokio::test]
async fn departing_peer_is_removed_from_others_lists() {
    let addr = start(50, None).await;
    let mut alice = register(addr, "alice").await;
    let mut bob = register(addr, "bob").await;
    assert_eq!(recv(&mut alice).await["peers"], json!(["bob"]));
    drop(bob.close(None).await);
    drop(bob);
    let update = recv(&mut alice).await;
    assert_eq!(update, json!({"type":"peers","peers":[]}));
}

#[tokio::test]
async fn rate_limit_closes_a_flooding_connection() {
    let addr = start(3, None).await;
    let mut alice = register(addr, "alice").await;
    for _ in 0..5 {
        send(
            &mut alice,
            json!({"type":"signal","to":"nobody","payload":{}}),
        )
        .await;
    }
    let mut saw_limit = false;
    for _ in 0..10 {
        let msg = tokio::time::timeout(Duration::from_secs(5), alice.next()).await;
        match msg {
            Ok(Some(Ok(Message::Text(t)))) => {
                if t.contains("rate limit") {
                    saw_limit = true;
                    break;
                }
            }
            _ => break,
        }
    }
    assert!(saw_limit, "expected a rate-limit error");
}

#[tokio::test]
async fn serves_static_files_and_blocks_traversal() {
    let dir = std::env::temp_dir().join(format!("cortex-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>hub</title>").unwrap();
    std::fs::write(dir.join("app.js"), "console.log(1)").unwrap();
    let addr = start(50, Some(dir.clone())).await;

    let index = http_get(addr, "/").await;
    assert!(index.starts_with("HTTP/1.1 200"), "{index}");
    assert!(index.contains("text/html"));
    assert!(index.contains("<title>hub</title>"));

    let js = http_get(addr, "/app.js").await;
    assert!(js.contains("text/javascript"), "{js}");

    let escape = http_get(addr, "/%2e%2e/Cargo.toml").await;
    assert!(escape.starts_with("HTTP/1.1 404"), "{escape}");
    let missing = http_get(addr, "/nope").await;
    assert!(missing.starts_with("HTTP/1.1 404"));
}

#[tokio::test]
async fn non_websocket_request_to_mesh_is_rejected() {
    let addr = start(50, None).await;
    let resp = http_get(addr, "/mesh").await;
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
}

#[tokio::test]
async fn timing_sanity_signal_round_trip_is_fast() {
    let addr = start(50, None).await;
    let mut alice = register(addr, "alice").await;
    let mut bob = register(addr, "bob").await;
    recv(&mut alice).await;
    let start = Instant::now();
    send(
        &mut alice,
        json!({"type":"signal","to":"bob","payload":{"n":1}}),
    )
    .await;
    let _ = recv(&mut bob).await;
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "{:?}",
        start.elapsed()
    );
}

/// Send a raw WebSocket upgrade and return the first response bytes.
async fn raw_upgrade(addr: std::net::SocketAddr) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = "GET /mesh HTTP/1.1\r\nHost: test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
               Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut buf))
        .await
        .expect("timed out")
        .unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test]
async fn unregistered_websockets_are_capped_with_503() {
    let addr = start_with_pre_auth(50, None, 2).await;
    // Two upgrades hold the two pre-auth slots until they register.
    let mut a = connect(addr).await;
    let _b = connect(addr).await;
    let refused = raw_upgrade(addr).await;
    assert!(refused.starts_with("HTTP/1.1 503"), "{refused}");

    // Registering frees a slot, so a new upgrade is accepted again.
    send(
        &mut a,
        json!({"type":"register","peer_id":"capped-a","token":token("capped-a")}),
    )
    .await;
    assert_eq!(recv(&mut a).await["type"], "registered");
    let accepted = raw_upgrade(addr).await;
    assert!(accepted.starts_with("HTTP/1.1 101"), "{accepted}");
}
