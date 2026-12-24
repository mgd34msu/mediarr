//! Network options of the whole process (Seerr's network settings): the order addresses are
//! tried in, how long name lookups are kept, the timeout of calls to outside APIs, and the
//! names whose cached lookups were flushed.
//!
//! The guard always keeps the answer of a lookup for a while, so that a request is connected
//! to the addresses it was checked against; these options only lengthen or shorten that while.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

/// How long a name lookup is kept when the DNS cache is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DnsCacheBounds {
    /// At least this long.
    pub min_ttl: Duration,
    /// At most this long; `None` for no upper bound.
    pub max_ttl: Option<Duration>,
}

/// The network options in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkOptions {
    /// IPv4 addresses are tried before IPv6 ones; otherwise the system resolver's order is kept.
    pub force_ipv4_first: bool,
    /// The DNS cache, when it is on.
    pub dns_cache: Option<DnsCacheBounds>,
    /// The timeout of a call to an outside API (metadata providers, artwork); `None` leaves
    /// each caller's own.
    pub api_request_timeout: Option<Duration>,
}

static OPTIONS: RwLock<NetworkOptions> =
    RwLock::new(NetworkOptions { force_ipv4_first: false, dns_cache: None, api_request_timeout: None });

/// A name lookup as the guard made it, for the list of cached names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DnsCacheEntry)]
pub struct DnsEntry {
    pub host: String,
    #[schema(value_type = Vec<String>)]
    pub addresses: Vec<IpAddr>,
    pub resolved_at: DateTime<Utc>,
}

struct Seen {
    addresses: Vec<IpAddr>,
    at: Instant,
    wall: DateTime<Utc>,
}

static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);
static FLUSHED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// Puts network options into effect from the next request on.
pub fn set_network_options(options: NetworkOptions) {
    *OPTIONS.write().unwrap_or_else(|e| e.into_inner()) = options;
}

/// The network options in force.
pub fn network_options() -> NetworkOptions {
    *OPTIONS.read().unwrap_or_else(|e| e.into_inner())
}

/// The timeout of a call to an outside API: the setting, else `fallback`.
pub fn api_request_timeout(fallback: Duration) -> Duration {
    network_options().api_request_timeout.unwrap_or(fallback)
}

/// How long a lookup is kept, given the guard's own `ttl`.
pub(crate) fn dns_ttl(ttl: Duration) -> Duration {
    match network_options().dns_cache {
        None => ttl,
        Some(bounds) => {
            // No upper bound leaves the time as it is; it does not keep a lookup for ever.
            let at_least = ttl.max(bounds.min_ttl);
            bounds.max_ttl.map_or(at_least, |max| at_least.min(max))
        }
    }
}

/// Addresses in the order they are tried.
pub(crate) fn ordered(mut addresses: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut seen = std::collections::HashSet::new();
    addresses.retain(|ip| seen.insert(*ip));
    if network_options().force_ipv4_first {
        addresses.sort_by_key(|ip| !ip.is_ipv4());
    }
    addresses
}

/// Notes a lookup, for [`dns_entries`].
pub(crate) fn note(host: &str, addresses: &[IpAddr], at: Instant) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.get_or_insert_with(HashMap::new)
        .insert(host.to_string(), Seen { addresses: addresses.to_vec(), at, wall: Utc::now() });
}

/// Whether the lookup of `host` made at `at` was flushed since.
pub(crate) fn flushed_since(host: &str, at: Instant) -> bool {
    FLUSHED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|flushed| flushed.get(host))
        .is_some_and(|when| *when >= at)
}

/// The names looked up and not yet expired or flushed, by name.
pub fn dns_entries() -> Vec<DnsEntry> {
    let ttl = dns_ttl(crate::policy::DNS_TTL);
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<DnsEntry> = seen
        .iter()
        .flat_map(|map| map.iter())
        .filter(|(host, s)| s.at.elapsed() < ttl && !flushed_since(host, s.at))
        .map(|(host, s)| DnsEntry { host: host.clone(), addresses: s.addresses.clone(), resolved_at: s.wall })
        .collect();
    out.sort_by(|a, b| a.host.cmp(&b.host));
    out
}

/// Forgets the cached lookups of `host` in every client: the next request looks it up again.
/// Returns whether a lookup of it was cached.
pub fn flush_dns(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let was = dns_entries().iter().any(|e| e.host == host);
    FLUSHED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(host.clone(), Instant::now());
    if let Some(seen) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        seen.remove(&host);
    }
    was
}
