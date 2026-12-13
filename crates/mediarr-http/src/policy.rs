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
//! # Destinations that are not registered
//!
//! Recognizing a registered service by machine and port cannot catch every way of reaching it:
//! a reverse proxy on another port, a second address family, a container network address. So
//! the rule for everything that is not registered depends on where it is, not on what it claims
//! to be. Addresses are sorted into this machine, private networks and the public internet.
//!
//! - While the live environment file lists real services, a private address that is not
//!   listed is not contacted at all, and a port on this machine only when it was declared a
//!   disposable test service (see [`crate::disposable`]). If the address of a listed service
//!   cannot be looked up, nothing can be told apart from it, and only declared test services
//!   are contacted.
//! - In safe mode, nothing on this machine or a private network is contacted unless it is
//!   registered, and public hosts only receive GET and HEAD. Download clients and media
//!   servers are registered with their read allowlists, so every call to them is judged by a
//!   list of known reads; the method alone says nothing (several of them change state on GET).
//! - Otherwise everything is allowed.
//!
//! A host name that pointed at one kind of destination and later points at another (a
//! registered service, this machine, a private network, the internet) is refused from then on:
//! a connection that is kept open still leads to the old place while a new check would judge
//! the new one.
//!
//! Hosts that legitimately need other methods while safe mode is on, such as a metadata
//! provider's login, are registered with [`Policy::allow_service`].

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::{HeaderMap, Method};
use url::{Host, Url};

use crate::allowlist::{Access, Candidate, ReadAllowlist};

/// Where an address is, as far as the default rule is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Reach {
    /// This machine.
    Local,
    /// A private, link-local, shared or otherwise non-public network.
    Private,
    /// The public internet.
    Public,
}

/// Whether an address (already reduced by [`plain`]) is anything but a public internet address.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || o[0] == 0
                // Shared address space (carrier-grade NAT, overlay networks): 100.64.0.0/10.
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                // Protocol assignments 192.0.0.0/24, benchmarking 198.18.0.0/15, reserved 240.0.0.0/4.
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xfe) == 18)
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7, link-local fe80::/10, site-local fec0::/10.
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] & 0xffc0) == 0xfec0
                // Documentation 2001:db8::/32, discard-only 100::/64.
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
        }
    }
}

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
    /// One of the user's real services, from the live environment file.
    live: bool,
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

/// What kind of destination a set of addresses is: the registered services on those machines
/// and where the addresses are.
type Class = (Vec<usize>, Option<Reach>);

#[derive(Debug, Clone)]
struct Resolved {
    at: Instant,
    ips: Vec<IpAddr>,
    class: Class,
    /// The name has pointed at different kinds of destination. It is refused from then on: an
    /// open connection may still lead to the old one.
    changed: bool,
}

/// Registered address services as machines: `(machine, port, entry)`, and the labels of live
/// services whose address could not be looked up.
#[derive(Debug, Default)]
struct Registered {
    nodes: Vec<(Node, u16, usize)>,
    unresolved_live: Vec<String>,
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
    /// The policy carries the user's real services: unknown private destinations are refused.
    protects_live: bool,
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
            protects_live: false,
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
        self.entries.is_empty() && self.default == DefaultAccess::Open && !self.protects_live
    }

    /// True when the policy carries the user's real services from the live environment file.
    pub fn protects_live(&self) -> bool {
        self.protects_live
    }

    /// Labels of the guarded hosts, in registration order.
    pub fn guard_labels(&self) -> Vec<&str> {
        self.entries.iter().filter(|e| matches!(e.rule, Rule::Guarded(_))).map(|e| e.label.as_str()).collect()
    }

    fn register(
        &mut self,
        label: String,
        service_url: &str,
        rule: Rule,
        live: bool,
    ) -> Result<(), GuardError> {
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
            live,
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
        self.register(label.into(), service_url, Rule::Guarded(allow), false)
    }

    /// Guards one of the user's real services, as [`Policy::guard_service`], and turns on the
    /// rules that keep requests away from private destinations the policy does not know.
    pub fn guard_live_service(
        &mut self,
        label: impl Into<String>,
        service_url: &str,
        allow: ReadAllowlist,
    ) -> Result<(), GuardError> {
        self.register(label.into(), service_url, Rule::Guarded(allow), true)?;
        self.protects_live = true;
        Ok(())
    }

    /// Guards a public domain and its subdomains.
    pub fn guard_domain(&mut self, label: impl Into<String>, domain: &str, allow: ReadAllowlist) {
        self.entries.push(Entry {
            label: label.into(),
            matcher: Matcher::Domain(clean_name(domain.trim_start_matches('.'))),
            base_path: String::new(),
            rule: Rule::Guarded(allow),
            live: false,
        });
    }

    /// Registers a service that may receive any request even under a read-only default.
    /// A guard on the same address takes precedence.
    pub fn allow_service(&mut self, label: impl Into<String>, service_url: &str) -> Result<(), GuardError> {
        self.register(label.into(), service_url, Rule::Open, false)
    }

    /// Adds every registration of `other` to this policy.
    pub fn merge(&mut self, other: &Policy) {
        self.entries.extend(other.entries.iter().cloned());
        self.protects_live |= other.protects_live;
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

    /// Addresses of a registered service's own host name. These define what is registered.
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
            Resolved { at: Instant::now(), ips: ips.clone(), class: (Vec::new(), None), changed: false },
        );
        ips
    }

    /// Every machine that hosts a registered address service.
    async fn registered(&self) -> Registered {
        let mut out = Registered::default();
        for (index, entry) in self.entries.iter().enumerate() {
            let Matcher::Address { host, port } = &entry.matcher else { continue };
            let ips = match host {
                HostSpec::Ip(ip) => vec![*ip],
                HostSpec::Name(name) => self.guard_ips(name).await,
            };
            if ips.is_empty() && entry.live {
                out.unresolved_live.push(entry.label.clone());
            }
            for node in self.nodes(&ips) {
                out.nodes.push((node, *port, index));
            }
        }
        out
    }

    fn reach(&self, ips: &[IpAddr]) -> Option<Reach> {
        let each: Vec<Reach> = ips
            .iter()
            .map(|ip| match self.node(*ip) {
                Node::Local => Reach::Local,
                Node::Remote(ip) if is_private(ip) => Reach::Private,
                Node::Remote(_) => Reach::Public,
            })
            .collect();
        // A name with addresses of several kinds is judged by the most restricted one.
        [Reach::Private, Reach::Local, Reach::Public].into_iter().find(|r| each.contains(r))
    }

    fn class(&self, ips: &[IpAddr], registered: &Registered) -> Class {
        let nodes = self.nodes(ips);
        let mut entries: Vec<usize> =
            registered.nodes.iter().filter(|(n, _, _)| nodes.contains(n)).map(|(_, _, i)| *i).collect();
        entries.sort_unstable();
        entries.dedup();
        (entries, self.reach(ips))
    }

    /// Resolves a request host name and records what kind of destination it points at.
    async fn resolve_request_name(&self, name: &str, registered: &Registered) -> Resolved {
        let previous = self.cached(name);
        if let Some(r) = &previous
            && (r.changed || r.at.elapsed() < self.dns_ttl)
        {
            return r.clone();
        }
        let ips = self.lookup(name).await;
        if ips.is_empty() {
            // Not an answer: nothing is learned, and the last real answer stays on record.
            return Resolved { at: Instant::now(), ips, class: (Vec::new(), None), changed: false };
        }
        let class = self.class(&ips, registered);
        let changed = previous.as_ref().is_some_and(|p| p.class != class);
        if changed {
            tracing::warn!(target: "mediarr::guard", host = name, "host name now points at a different kind of destination; it is refused until restart");
        }
        let resolved = Resolved { at: Instant::now(), ips, class, changed };
        self.dns.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), resolved.clone());
        resolved
    }

    /// The addresses a connection to `name` must use: the ones the most recent check saw.
    ///
    /// Fails for a name that has pointed at different kinds of destination, so a request can
    /// never be checked against one answer and connected to another.
    pub async fn connect_addresses(&self, name: &str) -> Result<Vec<SocketAddr>, String> {
        let name = clean_name(name);
        let registered = self.registered().await;
        let resolved = self.resolve_request_name(&name, &registered).await;
        if resolved.changed {
            return Err(changed_reason(&name));
        }
        if resolved.ips.is_empty() {
            return Err(format!("cannot resolve {name}"));
        }
        Ok(resolved.ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect())
    }

    /// The destination of a request as the policy sees it, for the audit log: where the
    /// addresses are and which port, whatever the URL calls it.
    pub async fn target_of(&self, url: &Url) -> String {
        let port = url.port_or_known_default().unwrap_or(0);
        let ips = match host_spec(url) {
            Some(HostSpec::Ip(ip)) => vec![ip],
            Some(HostSpec::Name(name)) => self.cached(&name).map(|r| r.ips).unwrap_or_default(),
            None => Vec::new(),
        };
        let mut places: Vec<String> = self
            .nodes(&ips)
            .into_iter()
            .map(|node| match node {
                Node::Local => "this-machine".to_string(),
                Node::Remote(ip) => ip.to_string(),
            })
            .collect();
        if places.is_empty() {
            places.push("unresolved".to_string());
        }
        format!("{}:{port}", places.join(","))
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

        let registered = self.registered().await;
        let guarded_nodes = &registered.nodes;
        let (request_nodes, reach) = match &host {
            HostSpec::Ip(ip) => (self.nodes(&[*ip]), self.reach(&[*ip])),
            HostSpec::Name(name) => {
                let resolved = self.resolve_request_name(name, &registered).await;
                if resolved.changed {
                    return Decision::Rejected { guard: "policy".into(), reason: changed_reason(name) };
                }
                (self.nodes(&resolved.ips), self.reach(&resolved.ips))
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
            return self.unregistered(method, port, reach, &registered.unresolved_live);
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
                self.unregistered(method, port, reach, &registered.unresolved_live)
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
        let Rule::Guarded(allow) = &guard.rule else {
            return self.unregistered(method, port, reach, &registered.unresolved_live);
        };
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

    /// The rule for a destination that is not registered. `reach` is `None` when its address
    /// could not be determined.
    fn unregistered(
        &self,
        method: &Method,
        port: u16,
        reach: Option<Reach>,
        unresolved_live: &[String],
    ) -> Decision {
        let reject = |guard: &str, reason: String| Decision::Rejected { guard: guard.to_string(), reason };
        let disposable = reach == Some(Reach::Local) && crate::disposable::is_declared(port);

        if self.protects_live && !disposable {
            if !unresolved_live.is_empty() {
                return reject(
                    &unresolved_live.join(","),
                    "the address of this protected service cannot be looked up, so no other destination can be told apart from it".into(),
                );
            }
            match reach {
                None => {
                    return reject(
                        "live-guard",
                        "the host cannot be resolved, so it cannot be told apart from a protected service"
                            .into(),
                    );
                }
                Some(Reach::Private) => {
                    return reject(
                        "live-guard",
                        "a private address that the live environment file does not list is not contacted while real services are protected".into(),
                    );
                }
                Some(Reach::Local) => {
                    return reject(
                        "live-guard",
                        format!(
                            "port {port} on this machine is neither a listed service nor a declared test service"
                        ),
                    );
                }
                Some(Reach::Public) => {}
            }
        }

        match self.default {
            DefaultAccess::Open => Decision::Unrestricted,
            DefaultAccess::ReadOnly => match reach {
                Some(Reach::Public) if method == Method::GET || method == Method::HEAD => Decision::Unrestricted,
                Some(Reach::Public) => reject(
                    "safe-mode",
                    format!("{method} requests are only sent to registered services while safe mode is on"),
                ),
                Some(Reach::Local | Reach::Private) => reject(
                    "safe-mode",
                    "only registered services are contacted on this machine and private networks while safe mode is on".into(),
                ),
                None => reject("safe-mode", "the host cannot be resolved".into()),
            },
        }
    }
}

fn changed_reason(name: &str) -> String {
    format!(
        "{name} has pointed at different kinds of destination since this process started; it is refused until restart"
    )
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
