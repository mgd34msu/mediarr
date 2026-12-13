//! In-process event bus.
//!
//! Every change to a resource is published here once. The realtime channel forwards events to
//! connected clients; services subscribe to react to each other without direct dependencies.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Created,
    Updated,
    Deleted,
    /// The whole collection changed; clients should fetch it again.
    Sync,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Position of the event in this process's stream; strictly increasing.
    pub seq: u64,
    pub at: DateTime<Utc>,
    /// What kind of thing changed, for example `tag`, `command` or `health`.
    pub resource: String,
    pub action: Action,
    /// The changed resource's id, when it has one.
    // Written as null when there is none, never left out.
    #[schema(required = true)]
    pub id: Option<i64>,
    /// The resource after the change, as the API returns it; null when deleted.
    pub body: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Arc<Event>>,
    seq: Arc<AtomicU64>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(1024)
    }
}

impl EventBus {
    /// `capacity` is how many events a slow subscriber may fall behind before it skips some.
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx, seq: Arc::new(AtomicU64::new(0)) }
    }

    /// Publishes an event to every current subscriber and returns it.
    pub fn publish<T: serde::Serialize>(
        &self,
        resource: &str,
        action: Action,
        id: Option<i64>,
        body: &T,
    ) -> Arc<Event> {
        let body = serde_json::to_value(body).unwrap_or(serde_json::Value::Null);
        let event = Arc::new(Event {
            seq: self.seq.fetch_add(1, Ordering::SeqCst) + 1,
            at: mediarr_db::now(),
            resource: resource.to_string(),
            action,
            id,
            body,
        });
        // No subscribers is not an error.
        let _ = self.tx.send(event.clone());
        event
    }

    pub fn deleted(&self, resource: &str, id: i64) -> Arc<Event> {
        self.publish(resource, Action::Deleted, Some(id), &serde_json::Value::Null)
    }

    pub fn subscribe(&self) -> Subscription {
        Subscription { rx: self.tx.subscribe() }
    }

    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

/// What a subscriber receives next.
#[derive(Debug, Clone, PartialEq)]
pub enum Received {
    Event(Arc<Event>),
    /// The subscriber fell behind and this many events were dropped for it. Its view of any
    /// resource may be stale.
    Skipped(u64),
    /// The bus is gone; no more events will arrive.
    Closed,
}

#[derive(Debug)]
pub struct Subscription {
    rx: broadcast::Receiver<Arc<Event>>,
}

impl Subscription {
    pub async fn recv(&mut self) -> Received {
        match self.rx.recv().await {
            Ok(event) => Received::Event(event),
            Err(broadcast::error::RecvError::Lagged(n)) => Received::Skipped(n),
            Err(broadcast::error::RecvError::Closed) => Received::Closed,
        }
    }

    /// The next event if one is already waiting.
    pub fn try_recv(&mut self) -> Option<Received> {
        match self.rx.try_recv() {
            Ok(event) => Some(Received::Event(event)),
            Err(broadcast::error::TryRecvError::Lagged(n)) => Some(Received::Skipped(n)),
            Err(broadcast::error::TryRecvError::Closed) => Some(Received::Closed),
            Err(broadcast::error::TryRecvError::Empty) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_subscriber_receives_each_event_in_order() {
        let bus = EventBus::new(16);
        let mut a = bus.subscribe();
        let mut b = bus.subscribe();
        bus.publish("tag", Action::Created, Some(1), &serde_json::json!({"label": "x"}));
        bus.deleted("tag", 1);
        for sub in [&mut a, &mut b] {
            let Received::Event(first) = sub.recv().await else { panic!("expected an event") };
            let Received::Event(second) = sub.recv().await else { panic!("expected an event") };
            assert_eq!((first.seq, first.action, first.id), (1, Action::Created, Some(1)));
            assert_eq!(first.body["label"], "x");
            assert_eq!((second.seq, second.action), (2, Action::Deleted));
            assert!(second.body.is_null());
        }
    }

    #[tokio::test]
    async fn events_published_before_subscribing_are_not_delivered() {
        let bus = EventBus::new(16);
        bus.publish("tag", Action::Created, Some(1), &1);
        let mut sub = bus.subscribe();
        assert_eq!(sub.try_recv(), None);
        bus.publish("tag", Action::Updated, Some(1), &2);
        assert!(matches!(sub.try_recv(), Some(Received::Event(e)) if e.seq == 2));
    }

    #[tokio::test]
    async fn a_slow_subscriber_is_told_how_much_it_missed() {
        let bus = EventBus::new(2);
        let mut sub = bus.subscribe();
        for i in 0..5 {
            bus.publish("tag", Action::Updated, Some(i), &i);
        }
        assert_eq!(sub.recv().await, Received::Skipped(3));
        assert!(matches!(sub.recv().await, Received::Event(e) if e.seq == 4));
    }

    #[tokio::test]
    async fn publishing_without_subscribers_is_fine_and_closing_is_reported() {
        let bus = EventBus::new(2);
        assert_eq!(bus.subscriber_count(), 0);
        bus.publish("tag", Action::Sync, None, &());
        let mut sub = bus.subscribe();
        drop(bus);
        assert_eq!(sub.recv().await, Received::Closed);
    }

    #[test]
    fn events_serialize_in_the_shape_clients_expect() {
        let event = Event {
            seq: 7,
            at: DateTime::parse_from_rfc3339("2026-12-13T10:00:00Z").unwrap().into(),
            resource: "rootFolder".into(),
            action: Action::Updated,
            id: Some(3),
            body: serde_json::json!({"path": "/x"}),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            serde_json::json!({"seq": 7, "at": "2026-12-13T10:00:00Z", "resource": "rootFolder", "action": "updated", "id": 3, "body": {"path": "/x"}})
        );
    }
}
