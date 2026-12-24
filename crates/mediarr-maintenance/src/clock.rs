//! Whether this machine's clock is right, asked of a time server (NTP).
//!
//! Indexer sign-ins, signed requests and download schedules go wrong when the clock is off:
//! a few minutes off is a warning, a day off an error. The server is configurable, so that
//! the question can stay on the local network (a router or a NAS), and the check can be
//! switched off.

use mediarr_core::Core;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};

/// The settings of the clock check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ClockCheckSettings {
    /// Whether the clock is checked at all.
    pub enabled: bool,
    /// The time server: a host name or address, with `:port` when it is not 123.
    pub server: String,
}

impl Default for ClockCheckSettings {
    fn default() -> Self {
        Self { enabled: true, server: mediarr_http::ntp::DEFAULT_SERVER.to_string() }
    }
}

impl Section for ClockCheckSettings {
    const KEY: &'static str = "clockCheck";

    fn validate(&self) -> Result<(), String> {
        let server = self.server.trim();
        if self.enabled && server.is_empty() {
            return Err("the clock check needs a time server".into());
        }
        if server.len() > 255 || server.contains('/') || server.contains(char::is_whitespace) {
            return Err("the time server is a host name or address, with :port when it is not 123".into());
        }
        Ok(())
    }
}

/// Off by more than this is a warning.
const WARN_SECONDS: f64 = 5.0 * 60.0;
/// Off by more than this is an error.
const ERROR_SECONDS: f64 = 24.0 * 60.0 * 60.0;

#[derive(Debug)]
pub struct ClockCheck(pub Core);

fn spoken(seconds: f64) -> String {
    let seconds = seconds.abs();
    if seconds >= 2.0 * 86_400.0 {
        format!("{:.0} days", seconds / 86_400.0)
    } else if seconds >= 2.0 * 3600.0 {
        format!("{:.0} hours", seconds / 3600.0)
    } else if seconds >= 120.0 {
        format!("{:.0} minutes", seconds / 60.0)
    } else {
        format!("{seconds:.0} seconds")
    }
}

#[async_trait::async_trait]
impl HealthCheck for ClockCheck {
    fn name(&self) -> &'static str {
        "SystemTimeCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings/clockCheck"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let settings: ClockCheckSettings = self.0.settings().get();
        if !settings.enabled {
            return Vec::new();
        }
        match self.0.http().clock_offset(&settings.server).await {
            Ok(reading) => {
                let offset = reading.offset;
                let direction = if offset > 0.0 { "behind" } else { "ahead of" };
                let message = format!(
                    "The clock of this machine is {} {direction} the time server {} ({}). Indexer sign-ins and signed requests fail when the clock is off; set the clock, or let the machine keep it with NTP.",
                    spoken(offset),
                    settings.server.trim(),
                    reading.server.ip()
                );
                if offset.abs() > ERROR_SECONDS {
                    vec![HealthIssue::new(Level::Error, message)]
                } else if offset.abs() > WARN_SECONDS {
                    vec![HealthIssue::new(Level::Warning, message)]
                } else {
                    Vec::new()
                }
            }
            Err(error) => vec![HealthIssue::new(
                Level::Notice,
                format!(
                    "The clock could not be checked: {error}. The time server is set under Settings, General."
                ),
            )],
        }
    }
}
