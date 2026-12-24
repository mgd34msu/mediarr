//! The health of the notifications themselves (upstream `NotificationStatusCheck`), the
//! housekeeping of their standing, and the announcing of changes in the application's health.

use std::collections::BTreeMap;
use std::time::Duration;

use mediarr_core::announce::{Body, HealthInfo};
use mediarr_core::events::{Action, EventBus, Received};
use mediarr_core::health::{Health, HealthCheck, HealthIssue, Level};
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

/// Slack notifications pointed at a Discord webhook, which takes Slack's format only partly
/// (upstream's SlackUrlCheck).
#[derive(Debug)]
pub struct SlackUrlCheck(pub Notifications);

#[async_trait::async_trait]
impl HealthCheck for SlackUrlCheck {
    fn name(&self) -> &'static str {
        "SlackUrlCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["notification"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        // The stored settings: the address as it is shown no longer has its path.
        let Ok(list) = self.0.store().all().await else { return Vec::new() };
        let names: Vec<String> = list
            .into_iter()
            .filter(|n| n.row.implementation == "Slack")
            .filter(|n| {
                n.row
                    .settings
                    .get("webHookUrl")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|url| url.to_ascii_lowercase().contains("discord"))
            })
            .map(|n| n.row.name)
            .collect();
        if names.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!(
                "These Slack notifications send to a Discord webhook; use a Discord notification instead: {}",
                names.join(", ")
            ),
        )]
    }
}

/// Mail that is to be signed or encrypted with PGP, and no gpg to do it with: such mail is
/// not sent at all.
#[derive(Debug)]
pub struct PgpCheck(pub Notifications);

#[async_trait::async_trait]
impl HealthCheck for PgpCheck {
    fn name(&self) -> &'static str {
        "PgpCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["notification"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.0.store().all().await else { return Vec::new() };
        // The keys users set for themselves are not seen from here; mail to one of them
        // that could not be encrypted is remembered.
        let signs = list.iter().any(|n| {
            n.row.implementation == "Email"
                && n.row.settings["pgpPrivateKey"].as_str().is_some_and(|key| !key.is_empty())
        });
        if !crate::pgp::missing(self.0.ctx(), signs).await {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Warning,
            "gpg could not be started, so mail that is to be signed or encrypted with PGP is not sent; install GnuPG",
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

/// What one check was last found to report.
#[derive(Debug)]
struct Standing {
    /// The highest level it reached since it last had no issue.
    level: Level,
    issues: Vec<HealthIssue>,
}

fn info(issue: &HealthIssue, level: Level) -> HealthInfo {
    HealthInfo {
        source: issue.source.clone(),
        level: match level {
            Level::Notice => "notice",
            Level::Warning => "warning",
            Level::Error => "error",
        }
        .into(),
        message: issue.message.clone(),
    }
}

/// What there is to announce now that `issues` are all there are, and `standings` as they
/// are from now on. A check is followed by its name and not by the words of its issues, which
/// hold counts, sizes and names that change while the trouble stays the same. It is told of
/// when it goes wrong, when it gets worse (a higher level, or a further issue), and as
/// restored when it has no issue left.
fn changes(standings: &mut BTreeMap<String, Standing>, issues: Vec<HealthIssue>) -> Vec<Body> {
    let mut checks: BTreeMap<String, Vec<HealthIssue>> = BTreeMap::new();
    for issue in issues {
        checks.entry(issue.source.clone()).or_default().push(issue);
    }
    let mut out = Vec::new();
    standings.retain(|check, before| {
        let lasting = checks.contains_key(check);
        if !lasting {
            // At the highest level, so that whoever was told of it is told of its end.
            for issue in &before.issues {
                out.push(Body::HealthRestored { issue: info(issue, before.level) });
            }
        }
        lasting
    });
    for (check, now) in checks {
        let Some(level) = now.iter().map(|i| i.level).max() else { continue };
        let before = standings.get(&check);
        let worse = |issue: &HealthIssue| match before {
            None => true,
            Some(before) => {
                let rose = level > before.level && issue.level == level;
                let further = now.len() > before.issues.len()
                    && !before.issues.iter().any(|b| b.message == issue.message);
                rose || further
            }
        };
        for issue in now.iter().filter(|i| worse(i)) {
            out.push(Body::HealthIssue { issue: info(issue, issue.level) });
        }
        let level = before.map_or(level, |b| b.level.max(level));
        standings.insert(check, Standing { level, issues: now });
    }
    out
}

/// How long after the start nothing is announced, while services and mounts come up.
const SETTLING: Duration = Duration::from_secs(15 * 60);

/// Turns the changes of the application's health into announcements. Nothing is announced
/// for the first minutes after the start; then the checks run once more, and whatever is
/// wrong is announced.
pub fn announce_health(health: Health, events: EventBus, started: chrono::DateTime<chrono::Utc>) {
    let mut subscription = events.subscribe();
    tokio::spawn(async move {
        let since = (mediarr_db::now() - started).to_std().unwrap_or_default();
        let settled = tokio::time::sleep(SETTLING.saturating_sub(since));
        tokio::pin!(settled);
        let mut settling = true;
        let mut standings = BTreeMap::new();
        loop {
            tokio::select! {
                () = &mut settled, if settling => {
                    settling = false;
                    // What was found while things came up may be gone without a check having
                    // run since.
                    health.run_all().await;
                }
                received = subscription.recv() => match received {
                    Received::Event(event) if event.resource == "health" && event.action == Action::Sync => {}
                    // A change of health may be among what was missed.
                    Received::Skipped(_) => {}
                    Received::Event(_) => continue,
                    Received::Closed => break,
                },
            }
            if !settling {
                for body in changes(&mut standings, health.issues()) {
                    events.announce(body);
                }
            }
        }
    });
}
