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
}

#[derive(Debug)]
pub struct Limiter {
    limit: Limit,
    state: Mutex<State>,
}

impl Limiter {
    pub fn new(limit: Limit) -> Self {
        Self { limit, state: Mutex::new(State { started: VecDeque::new(), held_until: None }) }
    }

    pub fn limit(&self) -> Limit {
        self.limit
    }

    /// Takes the next free slot when it is at most `patience` away and waits for it;
    /// otherwise takes nothing and says how far away it is.
    pub async fn acquire(&self, patience: Duration) -> Result<(), Duration> {
        let wait = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let span = self.limit.per;
            while state.started.front().is_some_and(|first| now.duration_since(*first) >= span) {
                state.started.pop_front();
            }
            // Slots are handed out in order: the nth request from now starts no earlier than
            // one span after the request `requests` places before it.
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
            wait
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        Ok(())
    }

    /// Sends nothing for `time` from now, as the provider asked.
    pub fn hold(&self, time: Duration) {
        let until = Instant::now() + time;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.held_until.is_none_or(|held| held < until) {
            state.held_until = Some(until);
        }
        // Slots already promised beyond the hold stay; slots inside it are given up.
        state.started.retain(|at| *at <= Instant::now());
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

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[tokio::test(start_paused = true)]
    async fn requests_beyond_the_limit_wait_for_the_window_to_move() {
        let limiter = Limiter::new(Limit::new(2, SECOND, "test"));
        let start = Instant::now();
        let mut started = Vec::new();
        for _ in 0..5 {
            limiter.acquire(Duration::from_secs(60)).await.unwrap();
            started.push(start.elapsed());
        }
        // Two at once, the next two a second later, the fifth a second after that.
        assert_eq!(started, [Duration::ZERO, Duration::ZERO, SECOND, SECOND, 2 * SECOND]);
        // In any window of one second at most two started.
        for (index, at) in started.iter().enumerate() {
            let within = started.iter().filter(|other| **other >= *at && **other < *at + SECOND).count();
            assert!(within <= 2, "{within} requests started within a second of request {index}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_request_a_second_is_kept_by_callers_that_ask_together() {
        let limiter = std::sync::Arc::new(Limiter::new(Limit::new(1, SECOND, "test")));
        let start = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let limiter = limiter.clone();
            tasks.push(tokio::spawn(async move {
                limiter.acquire(Duration::from_secs(60)).await.unwrap();
                start.elapsed()
            }));
        }
        let mut started = Vec::new();
        for task in tasks {
            started.push(task.await.unwrap());
        }
        started.sort();
        assert_eq!(started, [Duration::ZERO, SECOND, 2 * SECOND, 3 * SECOND]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_caller_is_told_how_long_instead_of_waiting_longer_than_it_will() {
        let limiter = Limiter::new(Limit::new(1, Duration::from_secs(10), "test"));
        limiter.acquire(SECOND).await.unwrap();
        let start = Instant::now();
        assert_eq!(limiter.acquire(SECOND).await, Err(Duration::from_secs(10)));
        assert_eq!(start.elapsed(), Duration::ZERO, "the refusal must not wait");
        // The refused caller took no slot: the next patient one gets the one it would have had.
        limiter.acquire(Duration::from_secs(10)).await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(10));
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_sent_while_the_provider_asked_us_to_stay_away() {
        let limiter = Limiter::new(Limit::new(100, SECOND, "test"));
        limiter.acquire(SECOND).await.unwrap();
        assert_eq!(limiter.held_for(), None);
        limiter.hold(Duration::from_secs(30));
        assert_eq!(limiter.held_for(), Some(Duration::from_secs(30)));
        assert_eq!(limiter.acquire(Duration::from_secs(5)).await, Err(Duration::from_secs(30)));
        // A shorter hold does not cut a longer one short.
        limiter.hold(Duration::from_secs(3));
        assert_eq!(limiter.held_for(), Some(Duration::from_secs(30)));

        let start = Instant::now();
        limiter.acquire(Duration::from_secs(60)).await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(30));
        assert_eq!(limiter.held_for(), None);
        limiter.acquire(Duration::ZERO).await.unwrap();
    }
}
