//! The health of the notifications themselves (upstream `NotificationStatusCheck`), the
//! housekeeping of their standing, and the announcing of changes in the application's health.

use std::collections::BTreeMap;

use mediarr_core::announce::{Body, HealthInfo};
use mediarr_core::events::{Action, EventBus, Received};
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::housekeeping::HousekeepingJob;

use crate::service::Notifications;

/// Notifications that keep failing and are left alone for a while.
#[derive(Debug)]
pub struct NotificationStatusCheck(pub Notifications);

#[async_trait::async_trait]
impl HealthCheck for NotificationStatusCheck {
    fn name(&self) -> &'static str {
        "NotificationStatusCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["notification"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let (blocked, total) = match self.0.blocked().await {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "notifications could not be read for the health check");
                return Vec::new();
            }
        };
        if blocked.is_empty() {
            return Vec::new();
        }
        if blocked.len() == total {
            return vec![HealthIssue::new(Level::Error, "All notifications are unavailable due to failures")];
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!("Notifications unavailable due to failures: {}", blocked.join(", ")),
        )]
    }
}

/// Removes the standing of notifications that are gone (upstream
/// `CleanupOrphanedNotificationStatus`).
#[derive(Debug)]
pub struct CleanupOrphanedNotificationStatus(pub Notifications);

#[async_trait::async_trait]
impl HousekeepingJob for CleanupOrphanedNotificationStatus {
    fn name(&self) -> &'static str {
        "CleanupOrphanedNotificationStatus"
    }

    async fn run(&self) -> Result<String, String> {
        let gone = self.0.store().clean_orphans().await.map_err(|e| e.to_string())?;
        Ok(format!("removed {gone} orphaned notification statuses"))
    }
}

/// Sets failure times in the future to now (upstream `FixFutureNotificationStatusTimes`).
#[derive(Debug)]
pub struct FixFutureNotificationStatusTimes(pub Notifications);

#[async_trait::async_trait]
impl HousekeepingJob for FixFutureNotificationStatusTimes {
    fn name(&self) -> &'static str {
        "FixFutureNotificationStatusTimes"
    }

    async fn run(&self) -> Result<String, String> {
        let fixed = self.0.store().fix_future_times().await.map_err(|e| e.to_string())?;
        Ok(format!("fixed {fixed} notification status times"))
    }
}

/// The issues of a health event, by what they are about.
fn issues_of(body: &serde_json::Value) -> Option<BTreeMap<(String, String), HealthInfo>> {
    let list = body.as_array()?;
    let mut out = BTreeMap::new();
    for item in list {
        let info = HealthInfo {
            source: item["source"].as_str().unwrap_or_default().to_string(),
            level: item["level"].as_str().unwrap_or("warning").to_lowercase(),
            message: item["message"].as_str().unwrap_or_default().to_string(),
        };
        out.insert((info.source.clone(), info.message.clone()), info);
    }
    Some(out)
}

/// Turns the changes of the application's health into announcements: an issue that appears
/// is announced as one, and one that goes away as restored. What was there at the start is
/// the baseline, and nothing is announced for the first minutes after the start, while
/// things settle.
pub fn announce_health(events: EventBus, started: chrono::DateTime<chrono::Utc>) {
    let mut subscription = events.subscribe();
    tokio::spawn(async move {
        let mut known: Option<BTreeMap<(String, String), HealthInfo>> = None;
        loop {
            match subscription.recv().await {
                Received::Event(event) if event.resource == "health" && event.action == Action::Sync => {
                    let Some(now) = issues_of(&event.body) else { continue };
                    let settled = mediarr_db::now() > started + chrono::Duration::minutes(15);
                    if let (Some(before), true) = (&known, settled) {
                        for (key, info) in &now {
                            if !before.contains_key(key) {
                                events.announce(Body::HealthIssue { issue: info.clone() });
                            }
                        }
                        for (key, info) in before {
                            if !now.contains_key(key) {
                                events.announce(Body::HealthRestored { issue: info.clone() });
                            }
                        }
                    }
                    known = Some(now);
                }
                Received::Event(_) | Received::Skipped(_) => {}
                Received::Closed => break,
            }
        }
    });
}
