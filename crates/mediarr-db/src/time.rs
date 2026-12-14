//! Timestamps.
//!
//! PostgreSQL stores microseconds; SQLite stores whatever text it is given. Every timestamp
//! written by Mediarr is truncated to microseconds so a value read back always equals the value
//! written, on both backends.

use chrono::{DateTime, DurationRound, TimeDelta, Utc};

pub type Timestamp = DateTime<Utc>;

/// The current time in UTC, at the precision the database keeps.
pub fn now() -> Timestamp {
    truncate(Utc::now())
}

/// Truncates a timestamp to the precision the database keeps.
pub fn truncate(t: Timestamp) -> Timestamp {
    t.duration_trunc(TimeDelta::microseconds(1)).unwrap_or(t)
}
