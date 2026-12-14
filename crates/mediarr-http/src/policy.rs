//! Decides, for every outbound request, whether it targets a guarded host and whether it may be sent.
//!
//! # How a host is recognized
//!
//! A guarded service is identified by the machine it runs on and its port, not by the text of
//! its URL. Two addresses name the same machine when they are equal after reduction: an IPv6
//! address that carries an IPv4 address inside it (see [`embedded`]) stands for that IPv4
//! address, and every address of this machine (loopback, the unspecified address, and each
//! interface address) counts as one. Host names are resolved at check time, for both the
//! request and the guard, so a name that points at a guarded machine is recognized whatever it
//! is called. The connection is then made to the addresses that were checked (see
//! [`Policy::connect_addresses`]).
//!
//! Safe mode is the exception to resolving every name: there a name that no registration
//! names is refused without being looked up (see below), so a registered service is reached
//! under the name or address it was registered with and under no other name.
//!
//! A request to a guarded machine on a port that was not registered is refused when the
//! machine is remote: nothing is known about what answers there. On this machine other ports
//! are ordinary (the test bed, the application itself) and fall under the rule for
//! destinations that are not registered, unless one of the user's real services runs here.
//!
//! # The user's real services
//!
//! A machine that hosts a service from the live environment file belongs to that file alone.
//! On such a machine, under every address, name and port, only the listed services are
//! contacted, each within its read allowlist. Nothing registered in code changes that, in
//! whatever order it is registered: not [`Policy::allow_service`], not
//! [`Policy::allow_web_content`], not another guard with a wider allowlist, not a disposable
//! declaration. Registering an open service or web content on an address or name the file
//! lists is an error where that can be told without a lookup, and has no effect where it
//! cannot. The same holds for a public domain where the user has an account
//! ([`Policy::guard_live_domain`]): every name under it is judged by that guard alone.
//!
//! # Destinations that are not registered
//!
//! Recognizing a registered service by machine and port cannot catch every way of reaching it:
//! a reverse proxy on another port, a second address family, a container network address. So
//! the rule for everything that is not registered depends on where it is, not on what it claims
//! to be. Addresses are sorted into this machine, private networks and the public internet.
//!
//! - While the live environment file lists real services, a private address that is not
//!   listed is not contacted at all, whatever was registered for it, and a port on this
//!   machine only when a test declared it disposable (see [`crate::disposable`]) or it was
//!   registered with [`Policy::allow_service`]. If the address of a listed service cannot be
//!   looked up, nothing can be told apart from it, and only declared test services are
//!   contacted.
//! - In safe mode a request is sent only to a registered service, within that service's read
//!   allowlist, or to a host registered as web content, with GET or HEAD. Nothing else is
//!   contacted, on this machine, on a private network or on the public internet. That
//!   includes the name service: a host name is looked up only when a registration names it
//!   (the name a service was registered under, a name under a guarded domain, the name of
//!   registered web content). Any other name is refused as it is written, before any lookup,
//!   even when it would have led to a registered machine. Download
//!   clients and media servers are registered with their read allowlists, so every call to
//!   them is judged by a list of known reads; the method alone says nothing (several of them
//!   change state on GET). [`Policy::allow_service`] opens nothing in safe mode.
//! - Otherwise everything is allowed.
//!
//! Safe mode is on for a policy that was built so, and for every policy in the process from
//! the moment the process is held to safe mode (`mediarr_fs::process_safe_mode`).
//!
//! A host name that pointed at one kind of destination and later points at another (a
//! registered service, this machine, a private network, the internet) is refused from then on:
//! a connection that is kept open still leads to the old place while a new check would judge
//! the new one.
//!
//! # Web content
//!
//! Metadata providers, indexers and artwork hosts are only ever read, and there are too many
//! of them to write an allowlist for each. They are registered with
//! [`Policy::allow_web_content`], which is deliberately narrow so that a download client or
//! media server does not end up registered this way by accident:
//!
//! - the registration names a public host by its DNS name: no address in any spelling, no
//!   single-label name, no name under a suffix used for private networks (`.local`, `.lan`,
//!   `.internal`, `localhost` and the like), no port. Only the default ports of http and https
//!   are covered;
//! - when a request is checked, every address the name resolves to must be on the public
//!   internet; a name that leads to this machine or a private network is refused;
//! - a host that is also registered as a service, or that leads to a machine with a
//!   registered service on any port, is not web content: the service's own rule decides;
//! - only GET and HEAD without a body are sent, to paths under the registered prefix, and a
//!   request that has the shape of a download client or media server command (SABnzbd's
//!   `api?mode=`, a JSON-RPC endpoint, a Plex library action and so on) is refused even then.
//!
//! The last point is a second line of defence, not a complete list: what keeps a download
//! client out is that it is registered as a service, with its allowlist.
//!
//! One provider hands out its reading token in exchange for the user's key in the body of a
//! POST. A registration can name that one sign-in ([`WebContent::login`]): a POST to exactly
//! that path of exactly that host, without a query and with a body of at most
//! [`WEB_LOGIN_BODY_LIMIT`] bytes, is then sent in safe mode as well. The body is not read by
//! the guard. Every other POST to web content stays refused.
//!
//! # Hosts that are never contacted
//!
//! The Servarr projects run servers that their applications call for metadata, updates,
//! indexer definitions and error reports. Mediarr resolves everything through the user's own
//! provider accounts, so a request for a host under one of [`SERVARR_DOMAINS`] is a mistake
//! wherever it comes from. It is refused in every mode, before anything else is looked at and
//! before the name is looked up, under the guard name [`SERVARR_GUARD`]; like every refusal it
//! is logged and written to the audit record. No registration opens such a host.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::{HeaderMap, Method};
use url::{Host, Url};

use crate::allowlist::{Access, Candidate, ReadAllowlist};

/// The registrable domains of the hosts the Servarr projects operate. Every name under one of
/// them is refused in every mode (see the module documentation).
pub const SERVARR_DOMAINS: [&str; 5] =
    ["sonarr.tv", "radarr.video", "lidarr.audio", "servarr.com", "prowlarr.com"];

/// The guard name under which a request for a Servarr-operated host is refused.
pub const SERVARR_GUARD: &str = "servarr-hosts";

/// The most bytes the body of a web content sign-in may have.
pub const WEB_LOGIN_BODY_LIMIT: usize = 4096;

/// The Servarr-operated domain that `host` is or lies under, however the name is written.
pub fn servarr_domain(host: &str) -> Option<&'static str> {
    let name = clean_name(host);
    SERVARR_DOMAINS.into_iter().find(|domain| under(&name, domain))
}

fn servarr_reason(domain: &str) -> String {
    format!("{domain} is operated by the Servarr projects, and Mediarr never contacts their hosts")
}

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
                // Documentation 2001:db8::/32 and 3fff::/20, discard-only 100::/64.
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] & 0xfff0) == 0x3ff0
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                // Benchmarking 2001:2::/48, ORCHID 2001:10::/28 and 2001:20::/28.
                || (s[0] == 0x2001 && s[1] == 0x0002 && s[2] == 0)
                || (s[0] == 0x2001 && matches!(s[1] & 0xfff0, 0x0010 | 0x0020))
                // Address translation for local use, 64:ff9b:1::/48.
                || (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1)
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

/// Every IPv4 address an IPv6 address carries inside it, for the forms that have one:
///
/// - IPv4-compatible `::a.b.c.d` and IPv4-translated `::ffff:0:a.b.c.d`;
/// - address translation (NAT64, RFC 6052): the well-known prefix `64:ff9b::/96`, and the
///   local-use prefix `64:ff9b:1::/48` in each layout a network may use inside it;
/// - 6to4 `2002:AABB:CCDD::/48`;
/// - Teredo `2001:0::/32`, which carries the client's address with its bits inverted;
/// - ISATAP, an interface identifier `0000:5efe:a.b.c.d` or `0200:5efe:a.b.c.d` under any
///   prefix (also inside a 6to4 address, which then carries two);
/// - 6over4 `fe80::a.b.c.d`.
///
/// IPv4-mapped `::ffff:a.b.c.d` is not here: it is the IPv4 address itself (see [`mapped`]).
/// Prefixes a network operator chooses for translation or tunnelling (RFC 6052
/// network-specific prefixes, 6rd) cannot be recognized from the address and are not covered.
fn embedded(v6: &Ipv6Addr) -> Vec<Ipv4Addr> {
    if v6.is_loopback() || v6.is_unspecified() {
        return Vec::new();
    }
    let s = v6.segments();
    let o = v6.octets();
    let last = Ipv4Addr::new(o[12], o[13], o[14], o[15]);
    let mut found = Vec::new();
    if s[..6] == [0, 0, 0, 0, 0, 0] || s[..6] == [0, 0, 0, 0, 0xffff, 0] {
        found.push(last);
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        found.push(last);
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1 {
        // The address sits after a prefix of 48, 56, 64 or 96 bits, skipping bits 64 to 71.
        found.push(Ipv4Addr::new(o[6], o[7], o[9], o[10]));
        found.push(Ipv4Addr::new(o[7], o[9], o[10], o[11]));
        found.push(Ipv4Addr::new(o[9], o[10], o[11], o[12]));
        found.push(last);
    }
    if s[0] == 0x2002 {
        found.push(Ipv4Addr::new(o[2], o[3], o[4], o[5]));
    }
    if s[0] == 0x2001 && s[1] == 0 {
        found.push(Ipv4Addr::new(!o[12], !o[13], !o[14], !o[15]));
    }
    if (s[4] & 0xfcff) == 0 && s[5] == 0x5efe {
        found.push(last);
    }
    if s[0] == 0xfe80 && s[1..6] == [0, 0, 0, 0, 0] {
        found.push(last);
    }
    found.dedup();
    found
}

/// An IPv4-mapped address `::ffff:a.b.c.d` as the IPv4 address it is: a connection to one is
/// a connection to the other. Every other address is returned as it is.
fn mapped(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        IpAddr::V4(_) => ip,
    }
}

/// The addresses a written address stands for: the IPv4 addresses it carries, or itself.
fn readings(ip: IpAddr) -> Vec<IpAddr> {
    let ip = mapped(ip);
    match ip {
        IpAddr::V4(_) => vec![ip],
        IpAddr::V6(v6) => {
            let inside = embedded(&v6);
            if inside.is_empty() { vec![ip] } else { inside.into_iter().map(IpAddr::V4).collect() }
        }
    }
}

/// Reduces an address to its plainest form: IPv6 spellings of an IPv4 address become IPv4.
fn plain(ip: IpAddr) -> IpAddr {
    readings(ip).first().copied().unwrap_or(ip)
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
    /// Web content: this host name, with its subdomains when asked for, on the default port
    /// of http or https.
    Web { name: String, subdomains: bool },
}

#[derive(Debug, Clone)]
enum Rule {
    /// Only requests on the read allowlist pass.
    Guarded(ReadAllowlist),
    /// Any request passes, where the rules for unregistered destinations would let the
    /// destination be vouched for. Never in safe mode.
    Open,
    /// GET and HEAD pass in safe mode (see the module documentation on web content), and a
    /// POST to `login` when the registration names a sign-in.
    Web { login: Option<String> },
}

/// A registered host.
#[derive(Debug, Clone)]
struct Entry {
    label: String,
    matcher: Matcher,
    /// Base path of the service (URL base) or path prefix of web content, without trailing
    /// slash. Empty for the root.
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
    /// Nothing is sent to a host that is not registered. This is safe mode.
    RegisteredOnly,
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
    /// The address belongs to one of the user's real services. It cannot be opened.
    #[error(
        "{host} belongs to {guard}, a real service from the live environment file: it stays read-only and nothing else can be registered there"
    )]
    LiveGuarded { host: String, guard: String },
    #[error("{host} cannot be registered as web content: {reason}")]
    NotWebContent { host: String, reason: String },
}

/// A place on the public web that is only ever read: a metadata provider, an indexer, an
/// artwork host. See the module documentation for what a registration must be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebContent {
    host: String,
    subdomains: bool,
    path: String,
    login: Option<String>,
}

impl WebContent {
    /// Content served by the host with this DNS name, on the default port of http or https.
    pub fn host(name: &str) -> Self {
        Self { host: name.to_string(), subdomains: false, path: String::new(), login: None }
    }

    /// Also covers every subdomain of the host (content delivery networks hand out many).
    pub fn and_subdomains(mut self) -> Self {
        self.subdomains = true;
        self
    }

    /// Covers only paths under `prefix`, which starts with `/`.
    pub fn under(mut self, prefix: &str) -> Self {
        self.path = prefix.to_string();
        self
    }

    /// The one sign-in of this host: a POST to exactly `path` is sent in safe mode too, so
    /// that the user's key can be exchanged for a reading token. The registration must then
    /// be of the host alone, without its subdomains.
    pub fn login(mut self, path: &str) -> Self {
        self.login = Some(path.to_string());
        self
    }
}

/// Suffixes of names that are used on private networks and never name a public host.
const PRIVATE_NAME_SUFFIXES: [&str; 11] = [
    "localhost",
    "local",
    "localdomain",
    "lan",
    "home",
    "home.arpa",
    "internal",
    "intranet",
    "corp",
    "private",
    "arpa",
];

/// True when `name` is `domain` or one of its subdomains.
fn under(name: &str, domain: &str) -> bool {
    name == domain || name.strip_suffix(domain).is_some_and(|head| head.ends_with('.'))
}

/// Requests that change state on a download client or media server although they are GET,
/// by the shape of their path (lower case, decoded) and query. Returns what it looks like.
fn service_command_shape(path: &str, query: &[(String, String)]) -> Option<&'static str> {
    let has = |name: &str| query.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    let segments: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    let segment = |name: &str| segments.contains(&name);
    let last = segments.last().copied().unwrap_or("");
    if last == "api" && has("mode") {
        return Some("a SABnzbd API call");
    }
    if segment("jsonrpc") || segment("jsonprpc") || segment("xmlrpc") || segment("rpc2") {
        return Some("a remote procedure call endpoint (NZBGet, aria2, rTorrent)");
    }
    if segment("transmission") {
        return Some("a Transmission endpoint");
    }
    if path.contains("/api/v2/")
        && ["torrents", "app", "transfer", "sync", "auth", "rss", "log"]
            .iter()
            .any(|area| path.contains(&format!("/api/v2/{area}/")))
    {
        return Some("a qBittorrent API call");
    }
    if segment("gui") && has("action") {
        return Some("a uTorrent API call");
    }
    if segment("webapi") {
        return Some("a Synology API call");
    }
    if segments.first() == Some(&":")
        || path.contains("/library/sections/")
        || path.contains("/library/optimize")
    {
        return Some("a Plex library action");
    }
    None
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
    /// Servers of a test that answer in place of public hosts. Always empty in a build of
    /// the application (see [`crate::disposable`]).
    pub(crate) stand_ins: crate::disposable::Slot,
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
            stand_ins: crate::disposable::Slot::default(),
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

/// The address a URL names when its host is an address, as it is written: a form that carries
/// another address inside it is judged by both.
fn written_address(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        Host::Domain(d) => clean_name(d).parse().ok(),
        Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
        Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
    }
}

fn labels(entries: &[&Entry]) -> String {
    let mut labels: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
    labels.dedup();
    labels.join(",")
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

    /// The rule this policy was built with. The rule in force is [`Policy::safe_mode`].
    pub fn default_access(&self) -> DefaultAccess {
        self.default
    }

    /// Whether safe mode rules apply to this policy right now: because it was built so, or
    /// because the process has been held to safe mode since. A process that is held stays
    /// held, so once this is true it never becomes false again.
    pub fn safe_mode(&self) -> bool {
        self.default == DefaultAccess::RegisteredOnly || mediarr_fs::process_safe_mode().is_some()
    }

    /// True when no host is registered and nothing restricts the others.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && !self.safe_mode() && !self.protects_live
    }

    /// True when the policy carries the user's real services from the live environment file.
    pub fn protects_live(&self) -> bool {
        self.protects_live
    }

    /// Labels of the guarded hosts, in registration order.
    pub fn guard_labels(&self) -> Vec<&str> {
        self.entries.iter().filter(|e| matches!(e.rule, Rule::Guarded(_))).map(|e| e.label.as_str()).collect()
    }

    /// Host, port and base path of a service URL.
    fn service_address(service_url: &str) -> Result<(HostSpec, u16, String), GuardError> {
        let invalid = || GuardError::InvalidUrl(service_url.to_string());
        let url = Url::parse(service_url).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid());
        }
        let (Some(host), Some(port)) = (host_spec(&url), url.port_or_known_default()) else {
            return Err(invalid());
        };
        Ok((host, port, trim_base(url.path())))
    }

    fn register(
        &mut self,
        label: String,
        service_url: &str,
        rule: Rule,
        live: bool,
    ) -> Result<(), GuardError> {
        let (host, port, base_path) = Self::service_address(service_url)?;
        self.entries.push(Entry { label, matcher: Matcher::Address { host, port }, base_path, rule, live });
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
    /// rules that keep requests away from private destinations the policy does not know. The
    /// machine the service runs on then belongs to the live services alone (see the module
    /// documentation).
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
        self.domain(label.into(), domain, allow, false);
    }

    /// Guards a public domain where the user has a real account, as [`Policy::guard_domain`].
    /// Like the machine of a real service, the domain then belongs to this guard alone:
    /// nothing else registered for a name under it is consulted.
    pub fn guard_live_domain(&mut self, label: impl Into<String>, domain: &str, allow: ReadAllowlist) {
        self.domain(label.into(), domain, allow, true);
    }

    fn domain(&mut self, label: String, domain: &str, allow: ReadAllowlist, live: bool) {
        self.entries.push(Entry {
            label,
            matcher: Matcher::Domain(clean_name(domain.trim_start_matches('.'))),
            base_path: String::new(),
            rule: Rule::Guarded(allow),
            live,
        });
    }

    /// The user's real services this policy knows: its own, and those of the live environment
    /// files of the process, which every client is given when it is built.
    fn live_entries(&self) -> impl Iterator<Item = &Entry> {
        let ambient = match crate::ambient::get() {
            Ok(Some(live)) => live.policy.entries.as_slice(),
            _ => &[],
        };
        self.entries.iter().chain(ambient).filter(|e| e.live)
    }

    /// Whether a registration names the host `name`: a service registered under that name, a
    /// guarded domain the name lies under, or web content it belongs to. Told from the text
    /// alone, without a lookup.
    fn names(&self, name: &str) -> bool {
        self.entries.iter().any(|entry| match &entry.matcher {
            Matcher::Address { host: HostSpec::Name(registered), .. } => registered == name,
            Matcher::Address { host: HostSpec::Ip(_), .. } => false,
            Matcher::Domain(domain) => under(name, domain),
            Matcher::Web { name: site, subdomains } => name == site || (*subdomains && under(name, site)),
        })
    }

    /// Whether `host` is this machine, as far as that can be told without a lookup.
    fn known_here(&self, host: &HostSpec) -> bool {
        match host {
            HostSpec::Ip(ip) => self.node(*ip) == Node::Local,
            HostSpec::Name(name) => under(name, "localhost"),
        }
    }

    /// The real service whose machine or name `host` is, as far as that can be told without
    /// a lookup.
    fn live_service_at(&self, host: &HostSpec) -> Option<&Entry> {
        self.live_entries().find(|e| match (&e.matcher, host) {
            (Matcher::Domain(domain), HostSpec::Name(name)) => under(name, domain),
            (Matcher::Address { host: HostSpec::Name(a), .. }, HostSpec::Name(b)) if a == b => true,
            (Matcher::Address { host: HostSpec::Ip(a), .. }, HostSpec::Ip(b)) => {
                let theirs = self.nodes(&[*b]);
                self.nodes(&[*a]).iter().any(|node| theirs.contains(node))
            }
            (Matcher::Address { host: service, .. }, _) => self.known_here(service) && self.known_here(host),
            _ => false,
        })
    }

    /// A real service that is known, without a lookup, to run on this machine.
    #[cfg(any(test, feature = "disposable"))]
    pub(crate) fn live_service_known_here(&self) -> Option<&str> {
        self.entries
            .iter()
            .filter(|e| e.live)
            .find(|e| matches!(&e.matcher, Matcher::Address { host, .. } if self.known_here(host)))
            .map(|e| e.label.as_str())
    }

    /// Vouches for the service at `service_url`: it is not one of the user's real services
    /// and may receive any request.
    ///
    /// This only matters while real services are protected, and only for a service on this
    /// machine: there it lifts the rule that an unlisted port is not contacted. It opens
    /// nothing in safe mode, nothing on a private address of another machine while real
    /// services are protected (such an address may be a second address of one of them), and
    /// nothing on a machine that hosts a real service. Registering an address or name of a
    /// real service is an error; where that can only be told by a lookup, the registration is
    /// accepted and has no effect. A guard on the same address takes precedence.
    pub fn allow_service(&mut self, label: impl Into<String>, service_url: &str) -> Result<(), GuardError> {
        let (host, _, _) = Self::service_address(service_url)?;
        if let Some(live) = self.live_service_at(&host) {
            let host = match host {
                HostSpec::Name(name) => name,
                HostSpec::Ip(ip) => ip.to_string(),
            };
            return Err(GuardError::LiveGuarded { host, guard: live.label.clone() });
        }
        self.register(label.into(), service_url, Rule::Open, false)
    }

    /// Registers a public host that is only read: in safe mode, GET and HEAD requests for
    /// paths under the registration are sent to it. See the module documentation for what a
    /// registration must be and what is refused at check time.
    pub fn allow_web_content(
        &mut self,
        label: impl Into<String>,
        content: WebContent,
    ) -> Result<(), GuardError> {
        let name = clean_name(&content.host);
        let refuse = |reason: &str| GuardError::NotWebContent {
            host: content.host.clone(),
            reason: reason.to_string(),
        };
        // A DNS name and nothing else: every spelling of an address, a port, a path or a
        // user name makes the URL parser see something other than this name as the host.
        let as_host = Url::parse(&format!("https://{name}/")).ok();
        let is_name = as_host.as_ref().is_some_and(|url| {
            matches!(url.host(), Some(Host::Domain(d)) if d == name)
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
        });
        let well_formed = name.split('.').all(|label| {
            !label.is_empty()
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
        if !is_name || !well_formed {
            return Err(refuse(
                "it is not a DNS host name (an address, a port or a path cannot be registered)",
            ));
        }
        if !name.contains('.') || PRIVATE_NAME_SUFFIXES.iter().any(|suffix| under(&name, suffix)) {
            return Err(refuse(
                "it is a name of this machine or a private network, where services live, not web content",
            ));
        }
        if let Some(domain) = servarr_domain(&name) {
            return Err(refuse(&servarr_reason(domain)));
        }
        let plain = |path: &str| {
            path.starts_with('/')
                && !path.contains(['%', '?', '#'])
                && canonical_path(path).is_ok_and(|p| p == path)
        };
        let path = trim_base(&content.path);
        if !path.is_empty() && !plain(&path) {
            return Err(refuse("the path prefix must start with `/` and be written plainly"));
        }
        if let Some(login) = &content.login {
            if content.subdomains {
                return Err(refuse("a sign-in is registered for one host, not for its subdomains"));
            }
            let inside = path.is_empty() || login.starts_with(&format!("{path}/"));
            if !plain(login) || login.ends_with('/') || !inside {
                return Err(refuse(
                    "the sign-in must be one path under the registered prefix, written plainly",
                ));
            }
        }
        let covers = |other: &str| name == other || (content.subdomains && under(other, &name));
        for entry in self.live_entries().chain(self.entries.iter().filter(|e| !e.live)) {
            let same = match &entry.matcher {
                Matcher::Address { host: HostSpec::Name(service), .. } => covers(service),
                Matcher::Domain(domain) => under(&name, domain) || covers(domain),
                _ => false,
            };
            if same && entry.live {
                return Err(GuardError::LiveGuarded { host: name, guard: entry.label.clone() });
            }
            if same && !matches!(entry.rule, Rule::Web { .. }) {
                return Err(refuse(&format!("it is registered as the service {}", entry.label)));
            }
        }
        self.entries.push(Entry {
            label: label.into(),
            matcher: Matcher::Web { name, subdomains: content.subdomains },
            base_path: path,
            rule: Rule::Web { login: content.login },
            live: false,
        });
        Ok(())
    }

    /// Adds every registration of `other` to this policy.
    pub fn merge(&mut self, other: &Policy) {
        self.entries.extend(other.entries.iter().cloned());
        self.protects_live |= other.protects_live;
    }

    // ----- machine identity ----------------------------------------------------------------------

    /// The addresses of this machine's network interfaces, as the system lists them.
    fn local_addresses(&self) -> Vec<IpAddr> {
        let mut slot = self.local.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ips)) = slot.as_ref()
            && at.elapsed() < LOCAL_TTL
        {
            return ips.clone();
        }
        let ips: Vec<IpAddr> = match if_addrs::get_if_addrs() {
            Ok(list) => list.into_iter().map(|i| mapped(i.ip())).collect(),
            Err(e) => {
                tracing::warn!(error = %e, "cannot list network interfaces; only loopback counts as this machine");
                Vec::new()
            }
        };
        *slot = Some((Instant::now(), ips.clone()));
        ips
    }

    /// Whether a connection to `ip` is a connection to this machine: loopback, the
    /// unspecified address or an interface address, also in IPv4-mapped form.
    fn is_here(&self, ip: IpAddr) -> bool {
        let ip = mapped(ip);
        ip.is_loopback() || ip.is_unspecified() || self.local_addresses().contains(&ip)
    }

    fn node(&self, ip: IpAddr) -> Node {
        self.nodes(&[ip]).first().copied().unwrap_or(Node::Remote(ip))
    }

    /// The machines a set of addresses stands for. An address that carries others inside it
    /// stands for each of them.
    fn nodes(&self, ips: &[IpAddr]) -> Vec<Node> {
        let mut nodes = Vec::new();
        for ip in ips {
            if self.is_here(*ip) {
                nodes.push(Node::Local);
                continue;
            }
            for reading in readings(*ip) {
                nodes.push(if self.is_here(reading) { Node::Local } else { Node::Remote(reading) });
            }
        }
        nodes.sort();
        nodes.dedup();
        nodes
    }

    // ----- name resolution -----------------------------------------------------------------------

    /// The addresses of a name, as the resolver gives them.
    async fn lookup(&self, name: &str) -> Vec<IpAddr> {
        let mut ips: Vec<IpAddr> = self.resolver.resolve(name).await.into_iter().map(mapped).collect();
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
            .map(|ip| {
                if self.is_here(*ip) {
                    return Reach::Local;
                }
                let inside = readings(*ip);
                // An address that only carries an address of this machine inside it goes
                // through a translator or tunnel first: it is not a port of this machine.
                let confined = inside.iter().any(|r| self.is_here(*r) || is_private(*r)) || is_private(*ip);
                if confined { Reach::Private } else { Reach::Public }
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
        // While a test has servers standing in for public hosts, the names of requests are
        // answered from its list and the resolver is not asked.
        let ips = match self.stand_ins.lookup(name) {
            Some(ips) => ips,
            None => self.lookup(name).await,
        };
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
    /// never be checked against one answer and connected to another. In safe mode it fails,
    /// without a lookup, for a name that no registration names.
    pub async fn connect_addresses(&self, name: &str) -> Result<Vec<SocketAddr>, String> {
        let name = clean_name(name);
        if let Some(domain) = servarr_domain(&name) {
            return Err(servarr_reason(domain));
        }
        if self.safe_mode() && !self.names(&name) {
            return Err(UNREGISTERED_NAME.to_string());
        }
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
            Some(HostSpec::Ip(ip)) => vec![written_address(url).unwrap_or(ip)],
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
        // Before everything else, and before the name is looked up.
        if let Some(domain) = url.host_str().and_then(servarr_domain) {
            return Decision::Rejected { guard: SERVARR_GUARD.into(), reason: servarr_reason(domain) };
        }
        let safe = self.safe_mode();
        if self.entries.is_empty() && !safe && !self.protects_live {
            return Decision::Unrestricted;
        }
        let Some(host) = host_spec(url) else {
            return Decision::Rejected { guard: "policy".into(), reason: "url has no host".into() };
        };
        let port = url.port_or_known_default().unwrap_or(0);
        // Safe mode contacts only what was registered, and looking a name up is a contact too:
        // the question goes to a name server, and says which host was about to be asked.
        if safe
            && let HostSpec::Name(name) = &host
            && !self.names(name)
        {
            return Decision::Rejected { guard: "safe-mode".into(), reason: UNREGISTERED_NAME.into() };
        }

        let registered = self.registered().await;
        let guarded_nodes = &registered.nodes;
        let (request_nodes, reach) = match &host {
            HostSpec::Ip(ip) => {
                let written = written_address(url).unwrap_or(*ip);
                (self.nodes(&[written]), self.reach(&[written]))
            }
            HostSpec::Name(name) => {
                let resolved = self.resolve_request_name(name, &registered).await;
                if resolved.changed {
                    return Decision::Rejected { guard: "policy".into(), reason: changed_reason(name) };
                }
                (self.nodes(&resolved.ips), self.reach(&resolved.ips))
            }
        };

        // What is registered for the machine or name this request goes to.
        let mut on_port: Vec<&Entry> = Vec::new();
        let mut live_here: Vec<&Entry> = Vec::new();
        let mut other_port_labels: Vec<&str> = Vec::new();
        let mut web: Vec<&Entry> = Vec::new();
        let mut service_here = false;
        for (index, entry) in self.entries.iter().enumerate() {
            match &entry.matcher {
                Matcher::Domain(d) => {
                    if let HostSpec::Name(name) = &host
                        && under(name, d)
                    {
                        service_here = true;
                        on_port.push(entry);
                        if entry.live {
                            live_here.push(entry);
                        }
                    }
                }
                Matcher::Web { name: site, subdomains } => {
                    if let HostSpec::Name(name) = &host
                        && (name == site || (*subdomains && under(name, site)))
                    {
                        web.push(entry);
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
                    service_here = true;
                    if entry.live {
                        live_here.push(entry);
                    }
                    if *entry_port == port {
                        on_port.push(entry);
                    } else if matches!(entry.rule, Rule::Guarded(_))
                        && (same_name || shared.iter().any(|n| matches!(n, Node::Remote(_))))
                    {
                        other_port_labels.push(&entry.label);
                    }
                }
            }
        }

        let other_port = |guard: String| Decision::Rejected {
            guard,
            reason: format!("port {port} is not a registered service on this guarded host"),
        };
        let declared = reach == Some(Reach::Local) && crate::disposable::is_declared(port);

        // A machine with one of the user's real services on it: only those services, by their
        // own allowlists. Whatever else was registered for it counts for nothing.
        let guards: Vec<&Entry> = if live_here.is_empty() {
            if !registered.unresolved_live.is_empty() && !declared {
                return Decision::Rejected {
                    guard: registered.unresolved_live.join(","),
                    reason: "the address of this protected service cannot be looked up, so no other destination can be told apart from it".into(),
                };
            }
            on_port.iter().copied().filter(|e| matches!(e.rule, Rule::Guarded(_))).collect()
        } else {
            let listed: Vec<&Entry> = on_port.iter().copied().filter(|e| e.live).collect();
            if listed.is_empty() {
                return other_port(labels(&live_here));
            }
            listed
        };

        // Several services can share one address behind a reverse proxy; the URL base tells them apart.
        let path = url.path();
        let within = |e: &&Entry| {
            e.base_path.is_empty() || path == e.base_path || path.starts_with(&format!("{}/", e.base_path))
        };
        if !guards.is_empty() {
            let Some(guard) = guards.iter().copied().filter(within).max_by_key(|e| e.base_path.len()) else {
                return Decision::Rejected {
                    guard: labels(&guards),
                    reason: format!("{path} is outside the base path of every guarded service on this host"),
                };
            };
            return Self::judge(guard, method, url, headers, body);
        }

        // An open registration vouches for a destination; it is believed only where a wrong
        // word could not reach a real service by another address.
        let vouched = on_port.iter().any(|e| matches!(e.rule, Rule::Open) && within(e));
        if vouched && !safe && (!self.protects_live || matches!(reach, Some(Reach::Local | Reach::Public))) {
            return Decision::Unrestricted;
        }
        if !other_port_labels.is_empty() {
            other_port_labels.dedup();
            return other_port(other_port_labels.join(","));
        }
        if safe && !web.is_empty() {
            return Self::web_content(&web, service_here, reach, method, url, headers, body);
        }
        self.unregistered(port, reach, declared, safe)
    }

    /// Judges a request to a guarded service by its read allowlist.
    fn judge(
        guard: &Entry,
        method: &Method,
        url: &Url,
        headers: &HeaderMap,
        body: Option<&[u8]>,
    ) -> Decision {
        let reject = |reason: String| Decision::Rejected { guard: guard.label.clone(), reason };
        let Rule::Guarded(allow) = &guard.rule else {
            return reject("this registration is not a guard".into());
        };
        let query = match Self::plain_request(url, headers) {
            Ok(query) => query,
            Err(reason) => return reject(reason),
        };
        let relative = &url.path()[guard.base_path.len()..];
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

    /// The query of a request, or why the request is not what it says: a header or parameter
    /// that asks the server for another method, or a second way of splitting the query.
    fn plain_request(url: &Url, headers: &HeaderMap) -> Result<Vec<(String, String)>, String> {
        if let Some(name) = METHOD_OVERRIDE_HEADERS.iter().find(|h| headers.contains_key(**h)) {
            return Err(format!("header `{name}` asks the server to use a different method"));
        }
        if url.query().is_some_and(|q| q.contains(';')) {
            return Err("query contains `;`, which some servers treat as a separator".into());
        }
        let query: Vec<(String, String)> =
            url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        if let Some((k, _)) =
            query.iter().find(|(k, _)| METHOD_OVERRIDE_PARAMS.iter().any(|p| k.eq_ignore_ascii_case(p)))
        {
            return Err(format!("query parameter `{k}` asks the server to use a different method"));
        }
        Ok(query)
    }

    /// Judges a request to a host registered as web content. Only reached in safe mode.
    fn web_content(
        sites: &[&Entry],
        service_here: bool,
        reach: Option<Reach>,
        method: &Method,
        url: &Url,
        headers: &HeaderMap,
        body: Option<&[u8]>,
    ) -> Decision {
        let reject = |reason: String| Decision::Rejected { guard: labels(sites), reason };
        if service_here {
            return reject("this host is also a registered service; a service is never web content".into());
        }
        match reach {
            Some(Reach::Public) => {}
            Some(Reach::Local | Reach::Private) => {
                return reject(
                    "web content is read from public addresses only, and this host leads to this machine or a private network".into(),
                );
            }
            None => return reject("the host cannot be resolved".into()),
        }
        if !matches!((url.scheme(), url.port_or_known_default()), ("http", Some(80)) | ("https", Some(443))) {
            return reject("web content is read on the default port of http or https only".into());
        }
        // The one sign-in a registration may name: this exact path, as it is written.
        let signs_in =
            |site: &&&Entry| matches!(&site.rule, Rule::Web { login: Some(login) } if url.path() == login);
        if method == Method::POST
            && let Some(site) = sites.iter().find(signs_in)
        {
            if url.query().is_some() {
                return reject("the sign-in of web content takes no query".into());
            }
            if let Err(reason) = Self::plain_request(url, headers) {
                return reject(reason);
            }
            if body.is_some_and(|b| b.len() > WEB_LOGIN_BODY_LIMIT) {
                return reject(format!(
                    "the body of a web content sign-in is at most {WEB_LOGIN_BODY_LIMIT} bytes"
                ));
            }
            return Decision::Allowed {
                guard: site.label.clone(),
                rule: "web content login",
                access: Access::Auth,
                body: None,
            };
        }
        if method != Method::GET && method != Method::HEAD {
            return reject(format!("{method} is not sent to web content, only GET and HEAD"));
        }
        if body.is_some_and(|b| !b.is_empty()) {
            return reject("a request for web content carries no body".into());
        }
        let query = match Self::plain_request(url, headers) {
            Ok(query) => query,
            Err(reason) => return reject(reason),
        };
        let path = match canonical_path(url.path()) {
            Ok(path) => path,
            Err(reason) => return reject(reason),
        };
        let inside = |site: &&&Entry| {
            site.base_path.is_empty()
                || path == site.base_path
                || path.starts_with(&format!("{}/", site.base_path))
        };
        let Some(site) = sites.iter().filter(inside).max_by_key(|site| site.base_path.len()) else {
            return reject(format!(
                "{} is outside the registered path of this web content",
                crate::audit::redact_path(&path)
            ));
        };
        if let Some(shape) = service_command_shape(&path.to_ascii_lowercase(), &query) {
            return reject(format!(
                "the request has the shape of {shape}; such a service is registered as a service with a read allowlist, not as web content"
            ));
        }
        Decision::Allowed { guard: site.label.clone(), rule: "web content", access: Access::Read, body: None }
    }

    /// The rule for a destination nothing is registered for. `reach` is `None` when its
    /// address could not be determined; `declared` is true for a port on this machine that a
    /// test declared disposable.
    fn unregistered(&self, port: u16, reach: Option<Reach>, declared: bool, safe: bool) -> Decision {
        let reject = |guard: &str, reason: String| Decision::Rejected { guard: guard.to_string(), reason };

        if self.protects_live && !declared {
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

        if !safe {
            return Decision::Unrestricted;
        }
        match reach {
            Some(Reach::Public) => reject(
                "safe-mode",
                "this host is not registered: while safe mode is on only registered services and registered web content are contacted".into(),
            ),
            Some(Reach::Local | Reach::Private) => reject(
                "safe-mode",
                "only registered services are contacted on this machine and private networks while safe mode is on".into(),
            ),
            None => reject("safe-mode", "the host cannot be resolved".into()),
        }
    }
}

/// Why safe mode refuses a host name that no registration names.
const UNREGISTERED_NAME: &str = "this host name is not registered, so it is not looked up: while safe mode is on only registered services and registered web content are contacted";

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
    fn every_ipv6_form_that_carries_an_ipv4_address_stands_for_it() {
        let inside = |text: &str| readings(text.parse().unwrap());
        let v4 = |text: &str| vec![text.parse::<IpAddr>().unwrap()];
        for form in [
            "::ffff:10.0.0.5",                      // IPv4-mapped
            "::10.0.0.5",                           // IPv4-compatible
            "::ffff:0:10.0.0.5",                    // IPv4-translated
            "64:ff9b::10.0.0.5",                    // address translation, well-known prefix
            "64:ff9b::a00:5",                       // the same, written in hexadecimal
            "2002:a00:5::1",                        // 6to4
            "2002:a00:5:ffff::dead:1",              // 6to4, any host of the site
            "2001:0:4136:e378:8000:63bf:f5ff:fffa", // Teredo: the client address, bits inverted
            "fe80::5efe:10.0.0.5",                  // ISATAP on the link
            "2001:db8:1:2:0:5efe:a00:5",            // ISATAP under a routed prefix
            "2001:db8:1:2:200:5efe:10.0.0.5",       // ISATAP, universal bit set
            "fe80::a00:5",                          // 6over4
        ] {
            assert_eq!(inside(form), v4("10.0.0.5"), "{form}");
            assert_eq!(plain(form.parse().unwrap()), "10.0.0.5".parse::<IpAddr>().unwrap(), "{form}");
        }
        // A 6to4 address with an ISATAP host inside it names two machines; both count.
        assert_eq!(
            inside("2002:a00:5::5efe:192.168.7.7"),
            ["10.0.0.5".parse::<IpAddr>().unwrap(), "192.168.7.7".parse().unwrap()]
        );
        // The local-use translation prefix: whichever layout the network uses, the address is found.
        for form in
            ["64:ff9b:1:a00:0:500::", "64:ff9b:1:a:0:5::", "64:ff9b:1:0:a:0:500:0", "64:ff9b:1::10.0.0.5"]
        {
            assert!(inside(form).contains(&"10.0.0.5".parse().unwrap()), "{form}: {:?}", inside(form));
        }
        // Addresses that carry nothing stay what they are.
        for own in ["2606:4700::1111", "2001:db8::1", "fd00::50", "fe80::1:2:3:4", "::1", "::"] {
            assert_eq!(inside(own), vec![own.parse::<IpAddr>().unwrap()], "{own}");
        }
    }

    #[test]
    fn an_address_inside_another_never_makes_a_destination_more_open() {
        let policy = Policy::new();
        let reach = |text: &str| policy.reach(&[text.parse().unwrap()]);
        // A public address stays public in the forms that only translate it.
        for public in ["93.184.216.34", "::ffff:93.184.216.34", "64:ff9b::93.184.216.34", "2002:5db8:d822::1"]
        {
            assert_eq!(reach(public), Some(Reach::Public), "{public}");
        }
        // A private address inside any form is private.
        for private in [
            "2002:a00:5::1",
            "2002:c0a8:101::1",
            "2001:0:4136:e378:8000:63bf:f5ff:fffa",
            "2001:db8:1:2:0:5efe:a00:5",
            "64:ff9b::10.0.0.5",
            "64:ff9b:1::8.8.8.8",
            "::10.0.0.5",
            "::ffff:0:10.0.0.5",
            "2002:6440:1::1",
        ] {
            assert_eq!(reach(private), Some(Reach::Private), "{private}");
        }
        // A public address inside a form that itself lives on a private network is private:
        // the outer address decides as much as the inner one.
        for mixed in ["fd00::5efe:93.184.216.34", "fe80::5efe:93.184.216.34", "fe80::5db8:d822"] {
            assert_eq!(reach(mixed), Some(Reach::Private), "{mixed}");
            assert_eq!(policy.node(mixed.parse().unwrap()), Node::Remote("93.184.216.34".parse().unwrap()));
        }
        // This machine reached through a translator or tunnel is the same machine to a guard,
        // but not a port of this machine: nothing declared or opened here applies to it.
        for tunnelled in ["2002:7f00:1::1", "64:ff9b::127.0.0.1", "::127.0.0.1", "fe80::5efe:127.0.0.1"] {
            assert_eq!(policy.node(tunnelled.parse().unwrap()), Node::Local, "{tunnelled}");
            assert_eq!(reach(tunnelled), Some(Reach::Private), "{tunnelled}");
        }
        for direct in ["127.0.0.1", "::1", "::ffff:127.0.0.1", "0.0.0.0", "::"] {
            assert_eq!(reach(direct), Some(Reach::Local), "{direct}");
        }
        // Ranges set aside for documentation, benchmarks and local translation are not public.
        for reserved in ["3fff::1", "2001:2::1", "2001:20::1", "64:ff9b:1::1", "2001:db8::1"] {
            assert_eq!(reach(reserved), Some(Reach::Private), "{reserved}");
        }
    }

    #[test]
    fn web_content_is_a_public_dns_name_and_nothing_else() {
        let register = |host: &str| Policy::new().allow_web_content("site", WebContent::host(host));
        for host in ["api.themoviedb.org", "Image.TMDB.org.", "coverartarchive.org", "provider.example"] {
            register(host).unwrap_or_else(|e| panic!("{host}: {e}"));
        }
        for host in [
            "127.0.0.1",
            "10.0.0.5",
            "93.184.216.34",
            "2130706433",
            "0x7f.1",
            "[::1]",
            "::1",
            "localhost",
            "nas",
            "sonarr.lan",
            "plex.local",
            "qbittorrent.internal",
            "box.home.arpa",
            "seedbox.example.org:8080",
            "seedbox.example.org/sabnzbd",
            "user@seedbox.example.org",
            "https://seedbox.example.org",
            "seedbox..example.org",
            "-seedbox.example.org",
            "seed box.example.org",
            "",
        ] {
            assert!(
                matches!(register(host), Err(GuardError::NotWebContent { .. })),
                "{host:?} was accepted as web content"
            );
        }
        for prefix in ["api", "/a/../b", "/a%2fb", "/a?b", "/a#b", "/a//b", "/a;b"] {
            let outcome =
                Policy::new().allow_web_content("site", WebContent::host("provider.example").under(prefix));
            assert!(matches!(outcome, Err(GuardError::NotWebContent { .. })), "{prefix}");
        }
        Policy::new().allow_web_content("site", WebContent::host("provider.example").under("/3/")).unwrap();
    }

    #[test]
    fn requests_shaped_like_download_client_and_media_server_commands_are_told_apart() {
        let shape = |url: &str| {
            let url = Url::parse(url).unwrap();
            let query: Vec<(String, String)> =
                url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
            service_command_shape(&url.path().to_ascii_lowercase(), &query)
        };
        for command in [
            "https://h.example/api?mode=pause",
            "https://h.example/sabnzbd/api?MODE=queue&name=delete&value=all&del_files=1",
            "https://h.example/jsonrpc/shutdown",
            "https://h.example/user:pass/jsonrpc/pausedownload",
            "https://h.example/jsonrpc?method=aria2.remove&params=x",
            "https://h.example/transmission/rpc",
            "https://h.example/api/v2/torrents/delete?hashes=all&deleteFiles=true",
            "https://h.example/qbittorrent/api/v2/app/shutdown",
            "https://h.example/gui/?action=remove&hash=x",
            "https://h.example/webapi/DownloadStation/task.cgi?method=delete",
            "https://h.example/library/sections/1/refresh",
            "https://h.example/:/scrobble?key=1",
        ] {
            assert!(shape(command).is_some(), "{command}");
        }
        for read in [
            "https://h.example/api?t=search&q=ubuntu&apikey=k",
            "https://h.example/api/v2/search?query=x",
            "https://h.example/3/movie/603?api_key=k",
            "https://h.example/t/p/w500/poster.jpg",
            "https://h.example/ws/2/release/abc?inc=recordings",
            "https://h.example/",
        ] {
            assert_eq!(shape(read), None, "{read}");
        }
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
