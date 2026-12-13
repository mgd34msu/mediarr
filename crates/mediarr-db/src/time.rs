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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_has_no_sub_microsecond_part() {
        for _ in 0..100 {
            assert_eq!(now().timestamp_subsec_nanos() % 1000, 0);
        }
    }

    #[test]
    fn truncate_drops_nanoseconds_only() {
        let t = DateTime::parse_from_rfc3339("2026-01-02T03:04:05.123456789Z").unwrap().with_timezone(&Utc);
        assert_eq!(truncate(t).to_rfc3339(), "2026-01-02T03:04:05.123456+00:00");
    }
}
