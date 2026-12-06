// SPDX-License-Identifier: MIT OR Apache-2.0
//! tpt-cortex binary. Plain HTTP and WebSocket; put a reverse proxy in front
//! for TLS (docs/decisions.md D2).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tpt_cortex::auth::Authenticator;
use tpt_cortex::registry::Registry;
use tpt_cortex::server::{self, AppState, DEFAULT_MAX_MSGS_PER_SEC};
use tpt_cortex::{discovery, registry};

#[derive(Debug)]
struct Config {
    bind: SocketAddr,
    static_dir: Option<PathBuf>,
    key_hex: Option<String>,
    key_file: Option<PathBuf>,
    mdns: bool,
    insecure_no_auth: bool,
    max_peers: usize,
}

const USAGE: &str = "\
tpt-cortex [OPTIONS]

  --bind ADDR          address to listen on (default 127.0.0.1:9911;
                       use 0.0.0.0:9911 only behind a proxy you trust)
  --static-dir DIR     serve the PWA build from DIR
  --key-file PATH      read the family key (64 hex characters) from PATH
  --no-mdns            do not announce on the LAN
  --max-peers N        peer limit (default 64)
  --insecure-no-auth   accept peers without a token (development only)

The family key can also be given in the TPT_CORTEX_KEY environment variable.
";

fn parse_args<I: Iterator<Item = String>>(mut args: I) -> Result<Config, String> {
    let mut cfg = Config {
        bind: "127.0.0.1:9911".parse().map_err(|e| format!("{e}"))?,
        static_dir: None,
        key_hex: std::env::var("TPT_CORTEX_KEY").ok(),
        key_file: None,
        mdns: true,
        insecure_no_auth: false,
        max_peers: registry::DEFAULT_MAX_PEERS,
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--bind" => cfg.bind = value()?.parse().map_err(|e| format!("bad --bind: {e}"))?,
            "--static-dir" => cfg.static_dir = Some(PathBuf::from(value()?)),
            "--key-file" => cfg.key_file = Some(PathBuf::from(value()?)),
            "--max-peers" => {
                cfg.max_peers = value()?
                    .parse()
                    .map_err(|e| format!("bad --max-peers: {e}"))?
            }
            "--no-mdns" => cfg.mdns = false,
            "--insecure-no-auth" => cfg.insecure_no_auth = true,
            "--help" | "-h" => return Err(USAGE.to_string()),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    Ok(cfg)
}

fn load_auth(cfg: &Config) -> Result<Option<Authenticator>, String> {
    let hex = match (&cfg.key_file, &cfg.key_hex) {
        (Some(path), _) => {
            Some(std::fs::read_to_string(path).map_err(|e| format!("cannot read key file: {e}"))?)
        }
        (None, Some(h)) => Some(h.clone()),
        (None, None) => None,
    };
    match hex {
        Some(h) => Authenticator::from_hex(&h).map(Some).map_err(|e| e.to_string()),
        None if cfg.insecure_no_auth => {
            tracing::warn!("running WITHOUT peer authentication (--insecure-no-auth)");
            Ok(None)
        }
        None => Err("no family key: set TPT_CORTEX_KEY or --key-file (or --insecure-no-auth for development)".into()),
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("{msg}");
            return std::process::ExitCode::from(2);
        }
    };
    let auth = match load_auth(&cfg) {
        Ok(a) => a,
        Err(msg) => {
            tracing::error!("{msg}");
            return std::process::ExitCode::from(2);
        }
    };

    let listener = match TcpListener::bind(cfg.bind).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("cannot bind {}: {e}", cfg.bind);
            return std::process::ExitCode::from(1);
        }
    };
    let port = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(cfg.bind.port());
    tracing::info!(
        "tpt-cortex listening on {} (mesh at /mesh, health at /health)",
        cfg.bind
    );

    let _mdns = if cfg.mdns {
        match discovery::announce(port) {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::warn!("mDNS announcement failed, continuing without it: {e}");
                None
            }
        }
    } else {
        None
    };

    let state = Arc::new(AppState {
        registry: Registry::new(cfg.max_peers),
        auth,
        static_dir: cfg.static_dir.clone(),
        started: Instant::now(),
        max_msgs_per_sec: DEFAULT_MAX_MSGS_PER_SEC,
        pre_auth: Arc::new(Semaphore::new(server::MAX_PRE_AUTH_CONNECTIONS)),
    });

    tokio::select! {
        res = server::serve(listener, state) => {
            if let Err(e) = res {
                tracing::error!("server stopped: {e}");
                return std::process::ExitCode::from(1);
            }
        }
        _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
    }
    std::process::ExitCode::SUCCESS
}
