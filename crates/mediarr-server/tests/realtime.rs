//! The realtime channel, over a real socket.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests open local sockets.

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::App;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(
    address: std::net::SocketAddr,
    path: &str,
    headers: &[(&'static str, &str)],
) -> Result<Socket, tungstenite::Error> {
    let mut request = format!("ws://{address}{path}").into_client_request().unwrap();
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket)
}

/// The next message that carries data, as JSON.
async fn next(socket: &mut Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), socket.next())
            .await
            .expect("a message within 20 seconds")
            .expect("the channel is open")
            .expect("a well-formed message");
        match message {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => continue,
            other => panic!("unexpected message {other:?}"),
        }
    }
}

#[tokio::test]
async fn changes_arrive_on_the_channel_as_they_happen() {
    let app = App::start().await;
    let address = app.listen().await;
    let mut socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(
        next(&mut socket).await,
        json!({ "type": "hello", "version": env!("CARGO_PKG_VERSION"), "safeMode": false })
    );

    let tag = app.post("/api/v1/tag", json!({ "label": "live" })).await.expect(StatusCode::CREATED);
    // Other things happen at start (the health check runs); the tag's event is among them, in order.
    let created = loop {
        let frame = next(&mut socket).await;
        assert_eq!(frame["type"], "event", "{frame}");
        if frame["resource"] == "tag" {
            break frame;
        }
    };
    assert_eq!((&created["action"], &created["id"], &created["body"]), (&json!("created"), &tag["id"], &tag));
    assert!(created["at"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().is_ok());

    app.delete(&format!("/api/v1/tag/{}", tag["id"])).await.expect(StatusCode::NO_CONTENT);
    let deleted = loop {
        let frame = next(&mut socket).await;
        if frame["resource"] == "tag" {
            break frame;
        }
    };
    assert_eq!(
        (&deleted["action"], &deleted["id"], &deleted["body"]),
        (&json!("deleted"), &tag["id"], &Value::Null)
    );
    assert!(deleted["seq"].as_u64().unwrap() > created["seq"].as_u64().unwrap());

    // A command shows its whole life: queued, started, finished.
    let command =
        app.post("/api/v1/command", json!({ "name": "Housekeeping" })).await.expect(StatusCode::CREATED);
    let mut seen = Vec::new();
    while seen.last().map(String::as_str) != Some("completed") {
        let frame = next(&mut socket).await;
        if frame["resource"] == "command" && frame["id"] == command["id"] {
            seen.push(frame["body"]["status"].as_str().unwrap().to_string());
        }
    }
    seen.dedup();
    assert_eq!(seen, vec!["queued", "started", "completed"]);

    // Two listeners get the same events.
    let mut second = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(next(&mut second).await["type"], "hello");
    let other = app.post("/api/v1/tag", json!({ "label": "both" })).await.expect(StatusCode::CREATED);
    for socket in [&mut socket, &mut second] {
        let frame = loop {
            let frame = next(socket).await;
            if frame["resource"] == "tag" {
                break frame;
            }
        };
        assert_eq!(frame["body"], other);
    }
    app.stop().await;
}

/// Browsers let any page open a WebSocket to any server. This one only talks to its own pages.
#[tokio::test]
async fn pages_of_other_sites_cannot_listen() {
    let app = App::start().await;
    let address = app.listen().await;
    let own = format!("http://{address}");
    for headers in [
        &[("origin", "http://evil.example")][..],
        &[("origin", "null")][..],
        &[("origin", own.as_str()), ("sec-fetch-site", "cross-site")][..],
        &[("host", "evil.example")][..],
    ] {
        match connect(address, "/api/v1/events", headers).await {
            Err(tungstenite::Error::Http(response)) => {
                assert!(
                    matches!(response.status().as_u16(), 403 | 421),
                    "{headers:?}: {}",
                    response.status()
                );
            }
            other => panic!("{headers:?}: expected a refusal, got {:?}", other.map(|_| "a connection")),
        }
    }
    let mut socket = connect(address, "/api/v1/events", &[("origin", own.as_str())]).await.unwrap();
    assert_eq!(next(&mut socket).await["type"], "hello");
    // A plain request to the channel's address is told what it is, in the usual shape.
    let plain = app.get("/api/v1/events").await;
    assert!(plain.status.is_client_error(), "{}", plain.status);
    app.stop().await;
}

/// A client that reads too slowly is not allowed to hold events back for everyone: it is told
/// that it missed some, and carries on from there.
#[tokio::test]
async fn a_listener_that_falls_behind_is_told_to_catch_up() {
    let app = App::start().await;
    let address = app.listen().await;
    let mut socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(next(&mut socket).await["type"], "hello");

    // Read up to a marker, so that everything before the flood is known to have arrived.
    let first = app.core.events().publish("flood", mediarr_core::events::Action::Sync, None, &Value::Null);
    while next(&mut socket).await["seq"] != first.seq {}

    // Far more than the socket and the channel's buffer hold, while nobody reads.
    let filler = "x".repeat(64 * 1024);
    for n in 0..6000 {
        app.core.events().publish("flood", mediarr_core::events::Action::Updated, Some(n), &filler);
        if n % 256 == 0 {
            tokio::task::yield_now().await;
        }
    }
    let last = app.core.events().publish("flood", mediarr_core::events::Action::Sync, None, &Value::Null);
    // Whatever else happened in between is part of the stream too.
    let between = last.seq - first.seq - 1;
    assert!(between >= 6000);

    let (mut delivered, mut skipped, mut previous) = (0u64, 0u64, first.seq);
    loop {
        let frame = next(&mut socket).await;
        match frame["type"].as_str().unwrap() {
            "resync" => skipped += frame["skipped"].as_u64().unwrap(),
            "event" => {
                let seq = frame["seq"].as_u64().unwrap();
                assert!(seq > previous, "events arrive in order");
                previous = seq;
                if seq == last.seq {
                    break;
                }
                delivered += 1;
            }
            other => panic!("unexpected frame type {other}"),
        }
    }
    assert!(skipped > 0, "the listener was never told that it missed events");
    assert_eq!(delivered + skipped, between, "every event was either delivered or counted as missed");
    app.stop().await;
}
