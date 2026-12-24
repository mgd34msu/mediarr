//! One rate limit per provider, shared by everything in the process that asks that provider.
//!
//! A limit is a number of requests in a span of time, counted over a sliding window: a
//! request may start when fewer than that many started within the last span. On top of it a
//! provider can tell us to stay away for a while (`Retry-After` on a 429 or 503); until then
//! nothing is sent to it at all.
//!
//! Waiting is bounded. A caller says how long it is willing to wait; when its turn is
//! further away than that, it is told how long instead of being made to wait, and the
//! gateway then falls back to the cache or to the next provider.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

/// The longest a provider is left alone because it asked to be. A site that asks for more than
/// this has sent something else than a time to wait, and must not stay silenced until the
/// next restart.
const LONGEST_HOLD: Duration = Duration::from_secs(24 * 3600);

/// A number of requests in a span of time, and where the number comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub requests: u32,
    pub per: Duration,
    /// Whether the provider publishes this limit or we chose it ourselves.
    pub source: &'static str,
}

impl Limit {
    pub const fn new(requests: u32, per: Duration, source: &'static str) -> Self {
        Self { requests, per, source }
    }
}

#[derive(Debug)]
struct State {
    /// When the requests of the last span started, oldest first.
    started: VecDeque<Instant>,
    /// The provider asked us to send nothing before this.
    held_until: Option<Instant>,
    /// How often it has asked so: a slot taken before the latest time is not to be used.
    holds: u64,
}

#[derive(Debug)]
pub struct Limiter {
    limit: Limit,
    state: Mutex<State>,
}

impl Limiter {
    pub fn new(limit: Limit) -> Self {
        Self { limit, state: Mutex::new(State { started: VecDeque::new(), held_until: None, holds: 0 }) }
    }

    pub fn limit(&self) -> Limit {
        self.limit
    }

    /// Takes the next free slot when it is at most `patience` away and waits for it;
    /// otherwise takes nothing and says how far away it is. A provider that asks to be left
    /// alone while the caller waits is left alone by the caller too.
    pub async fn acquire(&self, patience: Duration) -> Result<(), Duration> {
        let since = Instant::now();
        loop {
            let (wait, holds) = self.take(patience.saturating_sub(since.elapsed()))?;
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            if self.state.lock().unwrap_or_else(|e| e.into_inner()).holds == holds {
                return Ok(());
            }
        }
    }

    /// Takes the next free slot when it is at most `patience` away, and says how long it is
    /// until then and how often the provider had asked for quiet when it was taken.
    fn take(&self, patience: Duration) -> Result<(Duration, u64), Duration> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let span = self.limit.per;
        while state.started.front().is_some_and(|first| now.duration_since(*first) >= span) {
            state.started.pop_front();
        }
        // Slots are handed out in order: the nth request from now starts no earlier than one
        // span after the request `requests` places before it.
        let mut at = now;
        if state.started.len() >= self.limit.requests.max(1) as usize {
            let blocking = state.started[state.started.len() - self.limit.requests.max(1) as usize];
            at = at.max(blocking + span);
        }
        if let Some(until) = state.held_until {
            if until > now {
                at = at.max(until);
            } else {
                state.held_until = None;
            }
        }
        let wait = at.duration_since(now);
        if wait > patience {
            return Err(wait);
        }
        state.started.push_back(at);
        Ok((wait, state.holds))
    }

    /// Sends nothing for `time` from now, as the provider asked.
    pub fn hold(&self, time: Duration) {
        let until = Instant::now() + time.min(LONGEST_HOLD);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.held_until.is_none_or(|held| held < until) {
            state.held_until = Some(until);
        }
        // Slots that were promised and not yet used are given up; who waits for one takes a
        // new one.
        state.started.retain(|at| *at <= Instant::now());
        state.holds += 1;
    }

    /// How long the provider has asked us to stay away for, when it has.
    pub fn held_for(&self) -> Option<Duration> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .held_until
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .filter(|d| !d.is_zero())
    }
}
