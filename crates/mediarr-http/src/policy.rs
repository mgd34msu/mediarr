//! Decides, for every outbound request, whether it targets a guarded host and whether it may be sent.
//!
//! # How a host is recognized
//!
//! A guarded service is identified by the machine it runs on and its port, not by the text of
//! its URL. Two addresses name the same machine when they are equal after normalization:
//! IPv4-mapped and NAT64 IPv6 forms are reduced to the IPv4 address, and every address of this
//! machine (loopback, the unspecified address, and each interface address) counts as one. Host
//! names are resolved at check time, for both the request and the guard, so a name that points
//! at a guarded machine is recognized whatever it is called. The connection is then made to
//! the addresses that were checked (see [`Policy::connect_addresses`]).
//!
//! A request to a guarded machine on a port that was not registered is refused when the
//! machine is remote: nothing is known about what answers there. On this machine other ports
//! are ordinary (the test bed, the application itself) and fall under the default rule.
//!
//! A service reached through an address that leads to a different machine, such as a reverse
//! proxy on another host, cannot be recognized. Integrations must register the URL they are
//! configured with; that is the URL requests are sent to.
//!
//! # Default rule
//!
//! For hosts that are not registered, an open policy allows everything and a read-only policy
//! (safe mode) allows only GET and HEAD. Hosts that legitimately need other methods while
//! safe mode is on, such as a metadata provider's login, are registered with
//! [`Policy::allow_service`].

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::{HeaderMap, Method};
use url::{Host, Url};

use crate::allowlist::{Access, Candidate, ReadAllowlist};

/// A machine, as far as the guard can tell machines apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Node {
    /// This machine, under any of its addresses.
    Local,
    Remote(IpAddr),
}

/// The NAT64 well-known prefix `64:ff9b::/96` (RFC 6052): the last 32 bits are an IPv4 address.
fn nat64(v6: &Ipv6Addr) -> Option<Ipv4Addr> {
    let s = v6.segments();
    (s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0])
        .then(|| Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8))
}

/// Reduces an address to its plainest form: IPv6 spellings of an IPv4 address become IPv4.
fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() {
                return ip;
            }
            // `to_ipv4` covers both IPv4-mapped (::ffff:a.b.c.d) and IPv4-compatible (::a.b.c.d).
            match v6.to_ipv4().or_else(|| nat64(&v6)) {
                Some(v4) => IpAddr::V4(v4),
                None => ip,
            }
        }
    }
}

/// How a registered host is named.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HostSpec {
    Name(String),
    Ip(IpAddr),
}

#[derive(Debug, Clone)]
enum Matcher {
    /// A specific service address.
    Address { host: HostSpec, port: u16 },
    /// A public domain and all of its subdomains, on any port.
    Domain(String),
}

#[derive(Debug, Clone)]
enum Rule {
    /// Only requests on the read allowlist pass.
    Guarded(ReadAllowlist),
    /// Any request passes, also under a read-only default.
    Open,
}

/// A registered host.
#[derive(Debug, Clone)]
struct Entry {
    label: String,
    matcher: Matcher,
    /// Base path of the service (URL base), without trailing slash. Empty for the root.
    base_path: String,
    rule: Rule,
}

/// What happens to requests for hosts that are not registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefaultAccess {
    /// Everything is allowed.
    #[default]
    Open,
    /// Only GET and HEAD are allowed. Used by safe mode.
    ReadOnly,
}

/// Outcome of evaluating one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The host is not guarded and the request is within the default rule.
    Unrestricted,
    /// The host is guarded and the request is on its read allowlist.
    Allowed {
        guard: String,
        rule: &'static str,
        access: Access,
        /// When set, these bytes must be sent as the body in place of the caller's: the same
        /// content written so that every parser reads it the way the guard did.
        body: Option<Vec<u8>>,
    },
    /// The request is refused.
    Rejected { guard: String, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    #[error("guard url {0:?} is not a valid http(s) url")]
    InvalidUrl(String),
}

const DNS_TTL: Duration = Duration::from_secs(60);
const LOCAL_TTL: Duration = Duration::from_secs(30);
/// After a name starts or stops pointing at a guarded machine, connections to it are held off
/// this long, so a request checked against the old answer cannot connect using the new one.
const QUARANTINE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
struct Resolved {
    at: Instant,
    ips: Vec<IpAddr>,
    guarded: bool,
    quarantined_until: Option<Instant>,
}

/// Headers that ask a server to treat the request as a different method.
const METHOD_OVERRIDE_HEADERS: [&str; 4] =
    ["x-http-method-override", "x-http-method", "x-method-override", "x-original-method"];
/// Query parameters that do the same.
const METHOD_OVERRIDE_PARAMS: [&str; 4] =
    ["_method", "x-http-method-override", "x-http-method", "x-method-override"];

/// Turns a host name into addresses. The system resolver is used unless a policy is given another.
pub trait NameResolver: Send + Sync + std::fmt::Debug {
    fn resolve<'a>(&'a self, name: &'a str) -> Pin<Box<dyn Future<Output = Vec<IpAddr>> + Send + 'a>>;
}

#[derive(Debug)]
struct SystemResolver;

impl NameResolver for SystemResolver {
    fn resolve<'a>(&'a self, name: &'a str) -> Pin<Box<dyn Future<Output = Vec<IpAddr>> + Send + 'a>> {
        Box::pin(async move {
            match tokio::net::lookup_host((name, 0)).await {
                Ok(addrs) => addrs.map(|a| a.ip()).collect(),
                Err(_) => Vec::new(),
            }
        })
    }
}

/// The set of registered hosts and the default rule for all others.
#[derive(Debug)]
pub struct Policy {
    entries: Vec<Entry>,
    default: DefaultAccess,
    resolver: Arc<dyn NameResolver>,
    dns_ttl: Duration,
    dns: Mutex<HashMap<String, Resolved>>,
    local: Mutex<Option<(Instant, Vec<IpAddr>)>>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            default: DefaultAccess::Open,
            resolver: Arc::new(SystemResolver),
            dns_ttl: DNS_TTL,
            dns: Mutex::new(HashMap::new()),
            local: Mutex::new(None),
        }
    }
}

fn trim_base(path: &str) -> String {
    path.trim_end_matches('/').to_string()
}

fn clean_name(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn host_spec(url: &Url) -> Option<HostSpec> {
    match url.host()? {
        Host::Domain(d) => {
            let name = clean_name(d);
            // A name that is an address in disguise (possible for non-special parsers) is an address.
            Some(name.parse::<IpAddr>().map(|ip| HostSpec::Ip(plain(ip))).unwrap_or(HostSpec::Name(name)))
        }
        Host::Ipv4(ip) => Some(HostSpec::Ip(IpAddr::V4(ip))),
        Host::Ipv6(ip) => Some(HostSpec::Ip(plain(IpAddr::V6(ip)))),
    }
}

/// Percent-decodes a path and refuses anything a server might read differently than the guard:
/// encoded separators, double encoding, dot segments, control characters, parameters.
pub(crate) fn canonical_path(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
            let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) else {
                return Err("path contains a malformed percent escape".into());
            };
            if matches!(value, b'/' | b'\\' | b'%' | b'?' | b'#' | b';') {
                return Err("path contains an encoded separator".into());
            }
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let path = String::from_utf8(out).map_err(|_| "path is not valid UTF-8 after decoding".to_string())?;
    if path.chars().any(|c| c.is_control()) {
        return Err("path contains control characters".into());
    }
    if path.contains('\\') || path.contains(';') {
        return Err("path contains `\\` or `;`".into());
    }
    if path.contains("//") {
        return Err("path contains an empty segment".into());
    }
    if path.split('/').any(|seg| seg == "." || seg == "..") {
        return Err("path contains a dot segment".into());
    }
    Ok(path)
}

impl Policy {
    /// A policy with no registered hosts and an open default: everything is allowed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the rule for hosts that are not registered.
    pub fn with_default(mut self, default: DefaultAccess) -> Self {
        self.default = default;
        self
    }

    /// Replaces the name resolver and how long its answers are reused.
    pub fn with_resolver(mut self, resolver: Arc<dyn NameResolver>, ttl: Duration) -> Self {
        self.resolver = resolver;
        self.dns_ttl = ttl;
        self
    }

    pub fn set_default(&mut self, default: DefaultAccess) {
        self.default = default;
    }

    pub fn default_access(&self) -> DefaultAccess {
        self.default
    }

    /// True when no host is guarded and the default is open.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.default == DefaultAccess::Open
    }

    /// Labels of the guarded hosts, in registration order.
    pub fn guard_labels(&self) -> Vec<&str> {
        self.entries.iter().filter(|e| matches!(e.rule, Rule::Guarded(_))).map(|e| e.label.as_str()).collect()
    }

    fn register(&mut self, label: String, service_url: &str, rule: Rule) -> Result<(), GuardError> {
        let invalid = || GuardError::InvalidUrl(service_url.to_string());
        let url = Url::parse(service_url).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid());
        }
        let (Some(host), Some(port)) = (host_spec(&url), url.port_or_known_default()) else {
            return Err(invalid());
        };
        self.entries.push(Entry {
            label,
            matcher: Matcher::Address { host, port },
            base_path: trim_base(url.path()),
            rule,
        });
        Ok(())
    }

    /// Guards the service at `service_url` (scheme, host, port and optional URL base): only
    /// requests on `allow` are sent to it.
    pub fn guard_service(
        &mut self,
        label: impl Into<String>,
        service_url: &str,
        allow: ReadAllowlist,
    ) -> Result<(), GuardError> {
        self.register(label.into(), service_url, Rule::Guarded(allow))
    }

    /// Guards a public domain and its subdomains.
    pub fn guard_domain(&mut self, label: impl Into<String>, domain: &str, allow: ReadAllowlist) {
        self.entries.push(Entry {
            label: label.into(),
            matcher: Matcher::Domain(clean_name(domain.trim_start_matches('.'))),
            base_path: String::new(),
            rule: Rule::Guarded(allow),
        });
    }

    /// Registers a service that may receive any request even under a read-only default.
    /// A guard on the same address takes precedence.
    pub fn allow_service(&mut self, label: impl Into<String>, service_url: &str) -> Result<(), GuardError> {
        self.register(label.into(), service_url, Rule::Open)
    }

    /// Adds every registration of `other` to this policy.
    pub fn merge(&mut self, other: &Policy) {
        self.entries.extend(other.entries.iter().cloned());
    }

    // ----- machine identity ----------------------------------------------------------------------

    fn local_addresses(&self) -> Vec<IpAddr> {
        let mut slot = self.local.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ips)) = slot.as_ref()
            && at.elapsed() < LOCAL_TTL
        {
            return ips.clone();
        }
        let ips: Vec<IpAddr> = match if_addrs::get_if_addrs() {
            Ok(list) => list.into_iter().map(|i| plain(i.ip())).collect(),
            Err(e) => {
                tracing::warn!(error = %e, "cannot list network interfaces; only loopback counts as this machine");
                Vec::new()
            }
        };
        *slot = Some((Instant::now(), ips.clone()));
        ips
    }

    fn node(&self, ip: IpAddr) -> Node {
        let ip = plain(ip);
        if ip.is_loopback() || ip.is_unspecified() || self.local_addresses().contains(&ip) {
            Node::Local
        } else {
            Node::Remote(ip)
        }
    }

    fn nodes(&self, ips: &[IpAddr]) -> Vec<Node> {
        let mut nodes: Vec<Node> = ips.iter().map(|ip| self.node(*ip)).collect();
        nodes.sort();
        nodes.dedup();
        nodes
    }

    // ----- name resolution -----------------------------------------------------------------------

    async fn lookup(&self, name: &str) -> Vec<IpAddr> {
        let mut ips: Vec<IpAddr> = self.resolver.resolve(name).await.into_iter().map(plain).collect();
        ips.sort();
        ips.dedup();
        ips
    }

    fn cached(&self, name: &str) -> Option<Resolved> {
        self.dns.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned()
    }

    /// Addresses of a guard's own host name. These do not go through the quarantine logic:
    /// they define what is guarded.
    async fn guard_ips(&self, name: &str) -> Vec<IpAddr> {
        let key = format!("guard:{name}");
        if let Some(r) = self.cached(&key)
            && r.at.elapsed() < self.dns_ttl
        {
            return r.ips;
        }
        let ips = self.lookup(name).await;
        // Keep the last known answer when a lookup fails: a guard must not lapse on a DNS hiccup.
        let ips = if ips.is_empty() { self.cached(&key).map(|r| r.ips).unwrap_or_default() } else { ips };
        self.dns.lock().unwrap_or_else(|e| e.into_inner()).insert(
            key,
            Resolved { at: Instant::now(), ips: ips.clone(), guarded: true, quarantined_until: None },
        );
        ips
    }

    /// Every machine that hosts a guarded address service, with the labels and ports guarded there.
    async fn guarded_nodes(&self) -> Vec<(Node, u16, usize)> {
        let mut out = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let Matcher::Address { host, port } = &entry.matcher else { continue };
            let ips = match host {
                HostSpec::Ip(ip) => vec![*ip],
                HostSpec::Name(name) => self.guard_ips(name).await,
            };
            for node in self.nodes(&ips) {
                out.push((node, *port, index));
            }
        }
        out
    }

    /// Resolves a request host name, recording whether it points at a guarded machine.
    async fn resolve_request_name(&self, name: &str, guarded_nodes: &[(Node, u16, usize)]) -> Resolved {
        if let Some(r) = self.cached(name)
            && r.at.elapsed() < self.dns_ttl
        {
            return r;
        }
        let ips = self.lookup(name).await;
        let nodes = self.nodes(&ips);
        let guarded = guarded_nodes
            .iter()
            .any(|(n, _, i)| nodes.contains(n) && matches!(self.entries[*i].rule, Rule::Guarded(_)));
        let previous = self.cached(name);
        let flipped = previous.as_ref().is_some_and(|p| p.guarded != guarded);
        let resolved = Resolved {
            at: Instant::now(),
            ips,
            guarded,
            quarantined_until: if flipped {
                Some(Instant::now() + QUARANTINE)
            } else {
                previous.and_then(|p| p.quarantined_until).filter(|until| *until > Instant::now())
            },
        };
        self.dns.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), resolved.clone());
        resolved
    }

    /// The addresses a connection to `name` must use: the ones the most recent check saw.
    ///
    /// Fails while the name is quarantined after it started or stopped pointing at a guarded
    /// machine, so a request can never be checked against one answer and connected to another.
    pub async fn connect_addresses(&self, name: &str) -> Result<Vec<SocketAddr>, String> {
        let name = clean_name(name);
        let guarded_nodes = self.guarded_nodes().await;
        let resolved = self.resolve_request_name(&name, &guarded_nodes).await;
        if resolved.quarantined_until.is_some_and(|until| until > Instant::now()) {
            return Err(format!(
                "the address of {name} changed between guarded and unguarded; connections are paused briefly"
            ));
        }
        if resolved.ips.is_empty() {
            return Err(format!("cannot resolve {name}"));
        }
        Ok(resolved.ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect())
    }

    // ----- decision --------------------------------------------------------------------------------

    /// Evaluates a request. `body` must be the complete request body when there is one.
    pub async fn check(
        &self,
        method: &Method,
        url: &Url,
        headers: &HeaderMap,
        body: Option<&[u8]>,
    ) -> Decision {
        if self.is_empty() {
            return Decision::Unrestricted;
        }
        let Some(host) = host_spec(url) else {
            return Decision::Rejected { guard: "policy".into(), reason: "url has no host".into() };
        };
        let port = url.port_or_known_default().unwrap_or(0);

        let guarded_nodes = self.guarded_nodes().await;
        let request_nodes = match &host {
            HostSpec::Ip(ip) => self.nodes(&[*ip]),
            HostSpec::Name(name) => {
                if guarded_nodes.is_empty() {
                    Vec::new()
                } else {
                    self.nodes(&self.resolve_request_name(name, &guarded_nodes).await.ips)
                }
            }
        };

        // Registered entries this request's host and port belong to.
        let mut on_host: Vec<&Entry> = Vec::new();
        let mut other_port_labels: Vec<&str> = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            match &entry.matcher {
                Matcher::Domain(d) => {
                    if let HostSpec::Name(name) = &host
                        && (name == d || name.ends_with(&format!(".{d}")))
                    {
                        on_host.push(entry);
                    }
                }
                Matcher::Address { host: entry_host, port: entry_port } => {
                    let same_name =
                        matches!((&host, entry_host), (HostSpec::Name(a), HostSpec::Name(b)) if a == b);
                    let shared: Vec<&Node> = guarded_nodes
                        .iter()
                        .filter(|(node, _, i)| *i == index && request_nodes.contains(node))
                        .map(|(node, _, _)| node)
                        .collect();
                    if !same_name && shared.is_empty() {
                        continue;
                    }
                    if *entry_port == port {
                        on_host.push(entry);
                    } else if matches!(entry.rule, Rule::Guarded(_))
                        && (same_name || shared.iter().any(|n| matches!(n, Node::Remote(_))))
                    {
                        other_port_labels.push(&entry.label);
                    }
                }
            }
        }

        if on_host.is_empty() {
            if !other_port_labels.is_empty() {
                return Decision::Rejected {
                    guard: other_port_labels.join(","),
                    reason: format!("port {port} is not a registered service on this guarded host"),
                };
            }
            return self.default_decision(method);
        }

        // Several services can share one address behind a reverse proxy; the URL base tells them apart.
        let path = url.path();
        let within = |e: &&&Entry| {
            e.base_path.is_empty() || path == e.base_path || path.starts_with(&format!("{}/", e.base_path))
        };
        let guards: Vec<&&Entry> = on_host.iter().filter(|e| matches!(e.rule, Rule::Guarded(_))).collect();
        let chosen = if guards.is_empty() {
            // Only open registrations on this address.
            return if on_host.iter().any(|e| within(&e)) {
                Decision::Unrestricted
            } else {
                self.default_decision(method)
            };
        } else {
            guards.iter().copied().filter(within).max_by_key(|e| e.base_path.len())
        };
        let Some(guard) = chosen else {
            let labels: Vec<&str> = guards.iter().map(|g| g.label.as_str()).collect();
            return Decision::Rejected {
                guard: labels.join(","),
                reason: format!("{path} is outside the base path of every guarded service on this host"),
            };
        };
        let Rule::Guarded(allow) = &guard.rule else { return self.default_decision(method) };
        let reject = |reason: String| Decision::Rejected { guard: guard.label.clone(), reason };

        if let Some(name) = METHOD_OVERRIDE_HEADERS.iter().find(|h| headers.contains_key(**h)) {
            return reject(format!("header `{name}` asks the server to use a different method"));
        }
        if url.query().is_some_and(|q| q.contains(';')) {
            return reject("query contains `;`, which some servers treat as a separator".into());
        }
        let query: Vec<(String, String)> =
            url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        if let Some((k, _)) =
            query.iter().find(|(k, _)| METHOD_OVERRIDE_PARAMS.iter().any(|p| k.eq_ignore_ascii_case(p)))
        {
            return reject(format!("query parameter `{k}` asks the server to use a different method"));
        }
        let relative = &path[guard.base_path.len()..];
        let relative = if relative.is_empty() { "/" } else { relative };
        let relative = match canonical_path(relative) {
            Ok(p) => p,
            Err(reason) => return reject(reason),
        };
        match allow.evaluate(&Candidate { method, path: &relative, query: &query, body }) {
            Ok(allowed) => Decision::Allowed {
                guard: guard.label.clone(),
                rule: allowed.rule,
                access: allowed.access,
                body: allowed.body,
            },
            Err(reason) => reject(reason),
        }
    }

    fn default_decision(&self, method: &Method) -> Decision {
        match self.default {
            DefaultAccess::Open => Decision::Unrestricted,
            DefaultAccess::ReadOnly if method == Method::GET || method == Method::HEAD => {
                Decision::Unrestricted
            }
            DefaultAccess::ReadOnly => Decision::Rejected {
                guard: "safe-mode".into(),
                reason: format!(
                    "{method} requests are only sent to registered services while safe mode is on"
                ),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv6_spellings_of_ipv4_addresses_are_reduced() {
        let v4: IpAddr = "192.168.1.10".parse().unwrap();
        assert_eq!(plain("::ffff:192.168.1.10".parse().unwrap()), v4);
        assert_eq!(plain("::ffff:c0a8:10a".parse().unwrap()), v4);
        assert_eq!(plain("::192.168.1.10".parse().unwrap()), v4);
        assert_eq!(plain("64:ff9b::192.168.1.10".parse().unwrap()), v4);
        let v6: IpAddr = "2001:db8::1".parse().unwrap();
        assert_eq!(plain(v6), v6);
        let loopback: IpAddr = "::1".parse().unwrap();
        assert_eq!(plain(loopback), loopback);
    }

    #[test]
    fn every_address_of_this_machine_is_one_node() {
        let policy = Policy::new();
        for text in ["127.0.0.1", "127.8.9.10", "::1", "0.0.0.0", "::", "::ffff:127.0.0.1", "::ffff:0.0.0.0"]
        {
            assert_eq!(policy.node(text.parse().unwrap()), Node::Local, "{text}");
        }
        for ip in policy.local_addresses() {
            assert_eq!(policy.node(ip), Node::Local, "{ip}");
        }
        assert_eq!(policy.node("203.0.113.9".parse().unwrap()), Node::Remote("203.0.113.9".parse().unwrap()));
        assert_eq!(
            policy.node("::ffff:203.0.113.9".parse().unwrap()),
            Node::Remote("203.0.113.9".parse().unwrap())
        );
    }

    #[test]
    fn host_names_are_cleaned_and_disguised_addresses_recognized() {
        let spec = |u: &str| host_spec(&Url::parse(u).unwrap()).unwrap();
        assert_eq!(spec("http://Plex.TV./x"), HostSpec::Name("plex.tv".into()));
        assert_eq!(spec("http://2130706433/"), HostSpec::Ip("127.0.0.1".parse().unwrap()));
        assert_eq!(spec("http://0x7f.1/"), HostSpec::Ip("127.0.0.1".parse().unwrap()));
        assert_eq!(spec("http://[::ffff:10.1.2.3]:80/"), HostSpec::Ip("10.1.2.3".parse().unwrap()));
        assert_eq!(spec("http://127.0.0.1./"), HostSpec::Ip("127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn paths_a_server_could_read_differently_are_refused() {
        assert_eq!(canonical_path("/api/v3/series").unwrap(), "/api/v3/series");
        assert_eq!(canonical_path("/api/v1/%73earch").unwrap(), "/api/v1/search");
        assert_eq!(canonical_path("/Items/a%20b").unwrap(), "/Items/a b");
        for bad in [
            "/api/v3%2fcommand",
            "/api/v3%5Ccommand",
            "/api/%2573earch",
            "/api/v3/x;y=1",
            "/api/v3/x%3By",
            "/api//v3",
            "/api/./v3",
            "/api/%2e%2e/v3",
            "/api/v3/%zz",
            "/api/v3/%0a",
            "/api/v3/%ff",
            "/api/v3\\command",
            "/api/v3/%",
        ] {
            assert!(canonical_path(bad).is_err(), "{bad} must be refused");
        }
    }
}
