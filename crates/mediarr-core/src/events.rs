//! In-process event bus.
//!
//! A service that changes something a page shows publishes the change here: the resource the
//! change is to, or, when a change to one resource changes what is shown of another (a root
//! folder removed from under the versions that lived in it, or added back), an event for that
//! other resource as well. The realtime channel forwards events to connected
//! clients; services subscribe to react to each other without direct dependencies. That every
//! operation of the API that changes something is followed by an event naming what it changed
//! is checked operation by operation in the server's `realtime` tests.
//!
//! The bus also carries the one thing every service has to agree on: whether changes are
//! accepted at all right now. They are not while a backup is being loaded into the database,
//! and not after one was loaded, until the application is restarted; see [`Standing`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, watch};

use crate::error::{Error, Result};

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

/// Why the application has to be restarted before it changes anything again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestartRequired {
    /// What happened, in a sentence for people.
    pub reason: String,
    pub since: DateTime<Utc>,
}

/// Whether the application accepts changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Standing {
    /// Changes are accepted.
    #[default]
    Open,
    /// Changes wait for something that is going on right now; the text says what.
    Held(String),
    /// Nothing is changed again by this process: what it holds in memory no longer describes
    /// its data. The command queue and the scheduler stop when they see this.
    RestartRequired(RestartRequired),
}

/// Resource name of the event that announces that a restart is required.
pub const SYSTEM_RESOURCE: &str = "system";

#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Arc<Event>>,
    seq: Arc<AtomicU64>,
    standing: Arc<watch::Sender<Standing>>,
    /// Milliseconds between the signs of life a listener is sent; see [`EventBus::heartbeat`].
    heartbeat_ms: Arc<AtomicU64>,
}

/// How often a listener on the realtime channel is told that the connection is alive, when
/// nothing else changes: well within the 75 seconds after which the web interface gives a
/// silent connection up and connects again.
pub const HEARTBEAT: Duration = Duration::from_secs(25);

/// Keeps changes waiting for as long as it lives. Dropped, changes are accepted again; turned
/// into a required restart, they never are.
#[derive(Debug)]
pub struct Hold {
    bus: EventBus,
    settled: bool,
}

impl Hold {
    /// What was going on has changed the data under the running application: from here on a
    /// restart is required.
    pub fn require_restart(mut self, reason: impl Into<String>) -> RestartRequired {
        self.settled = true;
        self.bus.require_restart(reason)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if !self.settled {
            self.bus.standing.send_if_modified(|standing| {
                let held = matches!(standing, Standing::Held(_));
                if held {
                    *standing = Standing::Open;
                }
                held
            });
        }
    }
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
        let (standing, _) = watch::channel(Standing::Open);
        Self {
            tx,
            seq: Arc::new(AtomicU64::new(0)),
            standing: Arc::new(standing),
            heartbeat_ms: Arc::new(AtomicU64::new(HEARTBEAT.as_millis() as u64)),
        }
    }

    /// How often a listener on the realtime channel is sent a sign of life: [`HEARTBEAT`]
    /// unless [`EventBus::set_heartbeat`] said otherwise.
    pub fn heartbeat(&self) -> Duration {
        Duration::from_millis(self.heartbeat_ms.load(Ordering::Relaxed))
    }

    /// Changes how often listeners that connect from now on are sent a sign of life; at least
    /// every 10 milliseconds, at most every [`HEARTBEAT`]. For tests, which cannot wait 25
    /// seconds for one.
    pub fn set_heartbeat(&self, every: Duration) {
        let every = every.clamp(Duration::from_millis(10), HEARTBEAT);
        self.heartbeat_ms.store(every.as_millis() as u64, Ordering::Relaxed);
    }

    /// Whether changes are accepted right now.
    pub fn standing(&self) -> Standing {
        self.standing.borrow().clone()
    }

    /// Follows [`EventBus::standing`] as it changes.
    pub fn watch_standing(&self) -> watch::Receiver<Standing> {
        self.standing.subscribe()
    }

    /// The restart that is required, if one is.
    pub fn restart_required(&self) -> Option<RestartRequired> {
        match self.standing() {
            Standing::RestartRequired(required) => Some(required),
            _ => None,
        }
    }

    /// Refuses when changes are not accepted right now. Every operation that changes
    /// something asks this first; the refusal says why, and what to do.
    pub fn allow_change(&self) -> Result<()> {
        match &*self.standing.borrow() {
            Standing::Open => Ok(()),
            Standing::Held(why) => Err(Error::conflict(format!(
                "Nothing can be changed right now: {why}. Try again when that is done."
            ))),
            Standing::RestartRequired(required) => Err(Error::conflict(format!(
                "Nothing can be changed until Mediarr is restarted: {}",
                required.reason
            ))),
        }
    }

    /// Makes changes wait for as long as the returned hold lives. Refused when they already
    /// wait, or when a restart is required.
    pub fn hold_changes(&self, why: impl Into<String>) -> Result<Hold> {
        let mut refusal = Ok(());
        let taken = self.standing.send_if_modified(|standing| match standing {
            Standing::Open => {
                *standing = Standing::Held(why.into());
                true
            }
            _ => false,
        });
        if !taken {
            refusal = self.allow_change();
        }
        refusal?;
        if !taken {
            return Err(Error::conflict("Nothing can be changed right now. Try again in a moment."));
        }
        Ok(Hold { bus: self.clone(), settled: false })
    }

    /// From here on nothing is changed by this process, and everything that listens is told.
    /// The first reason stays.
    pub fn require_restart(&self, reason: impl Into<String>) -> RestartRequired {
        let mut now_required = None;
        self.standing.send_if_modified(|standing| {
            if matches!(standing, Standing::RestartRequired(_)) {
                return false;
            }
            let required = RestartRequired { reason: reason.into(), since: mediarr_db::now() };
            now_required = Some(required.clone());
            *standing = Standing::RestartRequired(required);
            true
        });
        match now_required {
            Some(required) => {
                self.publish(SYSTEM_RESOURCE, Action::Updated, None, &required);
                required
            }
            None => self
                .restart_required()
                .unwrap_or_else(|| RestartRequired { reason: String::new(), since: mediarr_db::now() }),
        }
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
    async fn changes_wait_while_held_and_are_over_once_a_restart_is_required() {
        let bus = EventBus::new(16);
        let mut events = bus.subscribe();
        assert_eq!(bus.standing(), Standing::Open);
        bus.allow_change().unwrap();

        let hold = bus.hold_changes("a backup is being restored").unwrap();
        let refused = bus.allow_change().unwrap_err();
        assert!(
            matches!(&refused, Error::Conflict(m) if m.contains("a backup is being restored")),
            "{refused}"
        );
        // One thing at a time.
        assert!(matches!(bus.hold_changes("another"), Err(Error::Conflict(_))));
        drop(hold);
        bus.allow_change().unwrap();
        assert_eq!(events.try_recv(), None, "holding and letting go changes nothing a page shows");

        let hold = bus.hold_changes("a backup is being restored").unwrap();
        let required = hold.require_restart("a backup was restored");
        assert_eq!(bus.restart_required(), Some(required.clone()));
        let refused = bus.allow_change().unwrap_err();
        assert!(
            matches!(&refused, Error::Conflict(m) if m.contains("until Mediarr is restarted") && m.contains("a backup was restored")),
            "{refused}"
        );
        let Some(Received::Event(event)) = events.try_recv() else { panic!("the restart was not announced") };
        assert_eq!((event.resource.as_str(), event.action), (SYSTEM_RESOURCE, Action::Updated));
        assert_eq!(event.body["reason"], "a backup was restored");
        // It stays required, for the first reason, and is announced once.
        assert_eq!(bus.require_restart("something else"), required);
        assert!(matches!(bus.hold_changes("later"), Err(Error::Conflict(_))));
        assert_eq!(events.try_recv(), None);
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
