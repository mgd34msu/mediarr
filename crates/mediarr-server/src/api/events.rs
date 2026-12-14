//! The realtime channel: a WebSocket that carries every change to a resource.
//!
//! The server only sends. The first message is `hello`; after that each change arrives as an
//! `event` with the resource as the API returns it. A client that falls too far behind is
//! told to `resync`: it missed events and should fetch what it shows again. A `ping` comes at
//! least every 25 seconds, so that a page can tell a quiet connection from a dead one: the
//! protocol's own pings, also sent, are not seen by page scripts.
//!
//! Pages of other sites cannot open the channel: see `crate::guard`.

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use mediarr_core::Core;
use mediarr_core::events::{Event, Received, Subscription};

use super::{ApiError, answers};

/// One message on the realtime channel; `type` says which kind.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum EventFrame<'a> {
    /// The first message on every connection.
    #[serde(rename_all = "camelCase")]
    Hello {
        /// Version of the server.
        version: &'static str,
        safe_mode: bool,
    },
    /// A resource changed.
    Event(&'a Event),
    /// This many events were not delivered; what the client shows may be stale.
    Resync { skipped: u64 },
    /// The connection is alive. Sent at least every 25 seconds; a client that hears nothing
    /// for much longer can take the connection as lost and connect again.
    Ping,
}

/// Opens the realtime channel: a WebSocket that carries every change to a resource.
///
/// The server only sends. Each message is a JSON text frame of the shape `EventFrame`
/// (`#/components/schemas/EventFrame`): first `hello`, then an `event` for each change, with
/// the resource as the API returns it. A client that falls too far behind is told to
/// `resync`: it missed events and should fetch what it shows again. A `ping` comes at least
/// every 25 seconds, whatever else is sent.
///
/// A request that is not a WebSocket upgrade is turned away in plain text, not in the usual
/// error shape.
#[utoipa::path(
    get,
    path = "/events",
    operation_id = "connectEvents",
    tag = "Events",
    responses(
        (status = 101, description = "The connection is now a WebSocket carrying `EventFrame` messages"),
        (status = 400, description = "Not a WebSocket upgrade request; the body says what is missing", body = String, content_type = "text/plain"),
        answers::OtherSite,
        super::auth::Unauthorized,
        (status = 426, description = "The connection cannot be upgraded", body = String, content_type = "text/plain"),
        answers::Internal
    )
)]
pub async fn connect(
    State(core): State<Core>,
    crate::auth::Caller(identity): crate::auth::Caller,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    // Subscribed before the upgrade completes, so nothing published in between is missed.
    let subscription = core.events().subscribe();
    let hello = EventFrame::Hello { version: env!("CARGO_PKG_VERSION"), safe_mode: core.fs().safe_mode() };
    let hello = serde_json::to_string(&hello).map_err(|e| mediarr_core::Error::Internal(e.to_string()))?;
    let every = core.events().heartbeat();
    Ok(upgrade.on_upgrade(move |socket| serve(socket, subscription, hello, every, identity)))
}

async fn serve(
    mut socket: WebSocket,
    mut events: Subscription,
    hello: String,
    every: std::time::Duration,
    identity: mediarr_users::Identity,
) {
    if socket.send(Message::Text(hello.into())).await.is_err() {
        return;
    }
    let mut ping = tokio::time::interval(every);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping.tick().await;
    loop {
        let text = tokio::select! {
            received = events.recv() => match received {
                // Each user sees only what they may: their own requests and issues, what they
                // are told about, and the rest by their permissions.
                Received::Event(event) if !crate::auth::visible(&event, &identity) => continue,
                Received::Event(event) => serde_json::to_string(&EventFrame::Event(&event)),
                Received::Skipped(skipped) => serde_json::to_string(&EventFrame::Resync { skipped }),
                Received::Closed => break,
            },
            _ = ping.tick() => {
                // The protocol's ping keeps proxies from closing the connection and finds dead
                // clients; the text one is what a page script can see.
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
                serde_json::to_string(&EventFrame::Ping)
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
