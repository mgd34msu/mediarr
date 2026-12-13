//! The realtime channel: a WebSocket that carries every change to a resource.
//!
//! The server only sends. The first message is `hello`; after that each change arrives as an
//! `event` with the resource as the API returns it. A client that falls too far behind is
//! told to `resync`: it missed events and should fetch what it shows again.
//!
//! Pages of other sites cannot open the channel: see `crate::guard`.

use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use mediarr_core::Core;
use mediarr_core::events::{Event, Received, Subscription};

use super::ApiError;

/// How often a ping is sent, so that proxies keep the connection and dead clients are noticed.
const PING_EVERY: Duration = Duration::from_secs(25);

#[derive(Debug, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Frame<'a> {
    #[serde(rename_all = "camelCase")]
    Hello {
        version: &'static str,
        safe_mode: bool,
    },
    Event(&'a Event),
    /// This many events were not delivered; what the client shows may be stale.
    Resync {
        skipped: u64,
    },
}

pub async fn connect(State(core): State<Core>, upgrade: WebSocketUpgrade) -> Result<Response, ApiError> {
    // Subscribed before the upgrade completes, so nothing published in between is missed.
    let subscription = core.events().subscribe();
    let hello = Frame::Hello { version: env!("CARGO_PKG_VERSION"), safe_mode: core.fs().safe_mode() };
    let hello = serde_json::to_string(&hello).map_err(|e| mediarr_core::Error::Internal(e.to_string()))?;
    Ok(upgrade.on_upgrade(move |socket| serve(socket, subscription, hello)))
}

async fn serve(mut socket: WebSocket, mut events: Subscription, hello: String) {
    if socket.send(Message::Text(hello.into())).await.is_err() {
        return;
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    loop {
        let text = tokio::select! {
            received = events.recv() => match received {
                Received::Event(event) => serde_json::to_string(&Frame::Event(&event)),
                Received::Skipped(skipped) => serde_json::to_string(&Frame::Resync { skipped }),
                Received::Closed => break,
            },
            _ = ping.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
                continue;
            }
            incoming = socket.recv() => match incoming {
                // Nothing a client sends means anything; reading is only how a close is noticed.
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => continue,
            },
        };
        let Ok(text) = text else { continue };
        if socket.send(Message::Text(text.into())).await.is_err() {
            break;
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}
