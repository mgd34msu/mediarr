//! The health of the notifications themselves (upstream `NotificationStatusCheck`), the
//! housekeeping of their standing, and the announcing of changes in the application's health.

use std::collections::BTreeMap;
use std::net::IpAddr;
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

/// An issue that was announced, followed until it is known to be gone.
#[derive(Debug)]
struct Trouble {
    /// As its check last reported it.
    issue: HealthIssue,
    /// The highest level it reached.
    level: Level,
    /// The look since which its check reports it without a break.
    since: u64,
    /// The last look at which its check reported it.
    last: u64,
}

/// The issues of each check that were announced and not yet reported as resolved.
#[derive(Debug, Default)]
struct Standings {
    /// How often the issues were looked at.
    looks: u64,
    checks: BTreeMap<String, Vec<Trouble>>,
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

fn is_number(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit()) && word.parse::<f64>().is_ok()
}

/// A word without the brackets and stops around it.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// What numbers in the messages of checks are followed by.
const UNITS: &[&str] = &[
    "second", "seconds", "minute", "minutes", "hour", "hours", "day", "days", "KiB", "MiB", "GiB", "TiB",
    "KB", "MB", "GB", "TB",
];

/// The words an issue is known again by. Messages hold counts, sizes, lists and the texts of
/// errors, which change while the trouble stays the same: only the first sentence counts, up to
/// a colon, without a count at its beginning, numbers with their unit, and IP addresses. Any
/// other number may be part of a name.
fn gist(message: &str) -> Vec<&str> {
    let mut gist = Vec::new();
    let mut words = message.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let mut end = word;
        if is_number(bare(word)) {
            match words.next_if(|next| UNITS.contains(&bare(next))) {
                Some(unit) => end = unit,
                None if gist.is_empty() => {}
                None => gist.push(word),
            }
        } else if bare(word).parse::<IpAddr>().is_err() {
            gist.push(word);
        }
        if end.ends_with([':', '.', ';']) {
            break;
        }
    }
    gist
}

/// Whether two issues of one check say the same of two things, such as two root folders: one
/// sentence with another name in it. When that is not certain the answer is no, because the
/// one may be the other in new words, as when all indexers fail and no longer some.
fn of_another_thing(one: &HealthIssue, other: &HealthIssue) -> bool {
    let (a, b) = (gist(&one.message), gist(&other.message));
    let ahead = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[ahead..], &b[ahead..]);
    let behind = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    let is_name = |words: &[&str]| {
        !words.is_empty()
            && words.len() * 2 <= ahead + behind
            && !words.iter().any(|word| word.ends_with(','))
            && !words.iter().all(|word| is_number(word.trim_end_matches(['.', ':', ';'])))
    };
    one.level == other.level && is_name(&a[..a.len() - behind]) && is_name(&b[..b.len() - behind])
}

impl Standings {
    /// What there is to announce now that `issues` are all there are. An issue is told of when
    /// it appears and when its level rises, not when only its words change, and as resolved
    /// when it is gone. A check that has something else to report from the look at which an
    /// issue is missing may mean the same trouble by it, or could not look at all; then the
    /// issue is resolved once that is gone too.
    fn changes(&mut self, issues: Vec<HealthIssue>) -> Vec<Body> {
        self.looks += 1;
        let look = self.looks;
        for issue in &issues {
            self.checks.entry(issue.source.clone()).or_default();
        }
        let mut reported: BTreeMap<String, Vec<HealthIssue>> = BTreeMap::new();
        for issue in issues {
            reported.entry(issue.source.clone()).or_default().push(issue);
        }
        let mut worse = Vec::new();
        let mut resolved = Vec::new();
        for (check, troubles) in &mut self.checks {
            let mut issues = reported.remove(check).unwrap_or_default();
            // The very same words first, because two things may share a gist.
            let same: [fn(&HealthIssue, &HealthIssue) -> bool; 2] =
                [|a, b| a.message == b.message, |a, b| gist(&a.message) == gist(&b.message)];
            for same in same {
                issues.retain(|issue| {
                    let known = troubles.iter_mut().find(|t| t.last < look && same(&t.issue, issue));
                    let Some(known) = known else { return true };
                    if issue.level > known.level {
                        known.level = issue.level;
                        worse.push(Body::HealthIssue { issue: info(issue, issue.level) });
                    }
                    if known.last + 1 < look {
                        known.since = look;
                    }
                    known.last = look;
                    known.issue = issue.clone();
                    false
                });
            }
            for issue in issues {
                worse.push(Body::HealthIssue { issue: info(&issue, issue.level) });
                troubles.push(Trouble { level: issue.level, issue, since: look, last: look });
            }
            let (mut there, gone): (Vec<_>, Vec<_>) =
                std::mem::take(troubles).into_iter().partition(|t| t.last == look);
            let (unclear, over): (Vec<_>, Vec<_>) = gone.into_iter().partition(|gone| {
                there.iter().any(|t| t.since > gone.last && !of_another_thing(&t.issue, &gone.issue))
            });
            for gone in over {
                // At the highest level, so that whoever was told of it is told of its end.
                resolved.push(Body::HealthRestored { issue: info(&gone.issue, gone.level) });
            }
            there.extend(unclear);
            *troubles = there;
        }
        self.checks.retain(|_, troubles| !troubles.is_empty());
        resolved.extend(worse);
        resolved
    }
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
        let mut standings = Standings::default();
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
                for body in standings.changes(health.issues()) {
                    events.announce(body);
                }
            }
        }
    });
}
