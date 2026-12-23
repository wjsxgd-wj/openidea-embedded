//! Tiny loopback WebSocket relay for event-driven plugin notifications.
//!
//! The plugin (WASM) cannot subscribe to stdout directly, so it normally has to
//! poll the Agent child process, and `host::schedule` cannot run faster than
//! 250 ms. When the plugin has the `events` and `net:127.0.0.1` capabilities it
//! connects to this loopback WebSocket instead; every line the Agent writes to
//! stdout is mirrored here, and the host fires `websocket-ready` as soon as
//! bytes arrive, so serial/debug output reaches the view without polling.
//!
//! The server binds an ephemeral loopback port and requires a random token in
//! the path. If binding fails the Agent keeps working over stdout only.

use futures_util::{SinkExt, StreamExt};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

pub type WsSender = broadcast::Sender<String>;

pub async fn start() -> Option<(WsSender, String)> {
    let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("agent ws relay: cannot bind loopback port: {error}");
            return None;
        }
    };
    let port = listener.local_addr().ok()?.port();
    let token = random_token();
    let path = format!("/ws/{token}");
    let url = format!("ws://127.0.0.1:{port}{path}");
    let (tx, _) = broadcast::channel::<String>(4096);
    let tx_loop = tx.clone();

    tokio::spawn(async move {
        loop {
            let Ok((stream, peer)) = listener.accept().await else { break };
            if !peer.ip().is_loopback() {
                continue;
            }
            let rx = tx_loop.subscribe();
            let expected_path = path.clone();
            tokio::spawn(async move {
                let callback = move |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
                    if req.uri().path() != expected_path {
                        return Err(ErrorResponse::new(Some("forbidden".into())));
                    }
                    Ok(resp)
                };
                let mut ws = match tokio_tungstenite::accept_hdr_async(stream, callback).await {
                    Ok(ws) => ws,
                    Err(_) => return,
                };
                let mut rx = rx;
                loop {
                    tokio::select! {
                        line = rx.recv() => {
                            match line {
                                Ok(text) => {
                                    if ws.send(Message::Text(text)).await.is_err() {
                                        break;
                                    }
                                }
                                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                Err(broadcast::error::RecvError::Closed) => break,
                            }
                        }
                        incoming = ws.next() => {
                            match incoming {
                                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                Some(Ok(Message::Ping(payload))) => {
                                    if ws.send(Message::Pong(payload)).await.is_err() {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            });
        }
    });

    Some((tx, url))
}

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut x = nanos ^ ((std::process::id() as u128) << 64) ^ 0x9e37_79b9_7f4a_7c15_u128;
    let mut out = String::with_capacity(64);
    for _ in 0..2 {
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
        x ^= x >> 33;
        x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        x ^= x >> 33;
        out.push_str(&format!("{x:032x}"));
    }
    out
}
