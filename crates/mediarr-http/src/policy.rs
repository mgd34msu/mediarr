//! Decides, for every outbound request, whether it targets a guarded host and whether it may be sent.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use http::Method;
use url::Url;

use crate::allowlist::{Access, Candidate, ReadAllowlist};

/// How a guarded host is recognized.
#[derive(Debug, Clone)]
enum HostMatch {
    /// A specific service address. `ips` are the addresses the host name resolved to when the
    /// guard was registered, so the same service reached under another name is still recognized.
    Address { host: String, port: u16, ips: Vec<IpAddr> },
    /// A public domain and all of its subdomains, on any port.
    Domain(String),
}

/// A host that only accepts requests on its read allowlist.
#[derive(Debug, Clone)]
pub struct Guard {
    label: String,
    matcher: HostMatch,
    /// Base path of the service (URL base), without trailing slash. Empty for the root.
    base_path: String,
    allow: ReadAllowlist,
}

/// Outcome of evaluating one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The host is not guarded.
    Unrestricted,
    /// The host is guarded and the request is on its read allowlist.
    Allowed { guard: String, rule: &'static str, access: Access },
    /// The host is guarded and the request is refused.
    Rejected { guard: String, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    #[error("guard url {0:?} is not a valid http(s) url")]
    InvalidUrl(String),
}

const DNS_TTL: Duration = Duration::from_secs(60);

/// The set of guarded hosts. An empty policy lets everything through.
#[derive(Debug, Default)]
pub struct Policy {
    guards: Vec<Guard>,
    dns: Mutex<HashMap<String, (Instant, Vec<IpAddr>)>>,
}

async fn lookup(host: &str, port: u16) -> Vec<IpAddr> {
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return vec![ip];
    }
    match tokio::net::lookup_host((host, port)).await {
        Ok(addrs) => {
            let mut ips: Vec<IpAddr> = addrs.map(|a| a.ip()).collect();
            ips.sort();
            ips.dedup();
            ips
        }
        Err(_) => Vec::new(),
    }
}

fn trim_base(path: &str) -> String {
    path.trim_end_matches('/').to_string()
}

impl Policy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.guards.is_empty()
    }

    pub fn guard_labels(&self) -> Vec<&str> {
        self.guards.iter().map(|g| g.label.as_str()).collect()
    }

    /// Guards the service at `service_url` (scheme, host, port and optional URL base).
    pub async fn guard_service(
        &mut self,
        label: impl Into<String>,
        service_url: &str,
        allow: ReadAllowlist,
    ) -> Result<(), GuardError> {
        let url = Url::parse(service_url).map_err(|_| GuardError::InvalidUrl(service_url.to_string()))?;
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
            return Err(GuardError::InvalidUrl(service_url.to_string()));
        };
        if !matches!(url.scheme(), "http" | "https") {
            return Err(GuardError::InvalidUrl(service_url.to_string()));
        }
        let host = host.to_ascii_lowercase();
        let ips = lookup(&host, port).await;
        self.guards.push(Guard {
            label: label.into(),
            matcher: HostMatch::Address { host, port, ips },
            base_path: trim_base(url.path()),
            allow,
        });
        Ok(())
    }

    /// Guards a public domain and its subdomains.
    pub fn guard_domain(&mut self, label: impl Into<String>, domain: &str, allow: ReadAllowlist) {
        self.guards.push(Guard {
            label: label.into(),
            matcher: HostMatch::Domain(domain.trim_start_matches('.').to_ascii_lowercase()),
            base_path: String::new(),
            allow,
        });
    }

    async fn resolve_cached(&self, host: &str, port: u16) -> Vec<IpAddr> {
        if let Some((at, ips)) = self.dns.lock().unwrap_or_else(|e| e.into_inner()).get(host)
            && at.elapsed() < DNS_TTL
        {
            return ips.clone();
        }
        let ips = lookup(host, port).await;
        self.dns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(host.to_string(), (Instant::now(), ips.clone()));
        ips
    }

    /// Evaluates a request. `body` must be the complete request body when there is one.
    pub async fn check(&self, method: &Method, url: &Url, body: Option<&[u8]>) -> Decision {
        if self.guards.is_empty() {
            return Decision::Unrestricted;
        }
        let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
            return Decision::Unrestricted;
        };
        let port = url.port_or_known_default().unwrap_or(0);

        // Only resolve when an address guard on this port exists and the name does not already match.
        let needs_dns = self.guards.iter().any(
            |g| matches!(&g.matcher, HostMatch::Address { host: h, port: p, .. } if *p == port && *h != host),
        );
        let request_ips = if needs_dns { self.resolve_cached(&host, port).await } else { Vec::new() };

        let on_host: Vec<&Guard> = self
            .guards
            .iter()
            .filter(|g| match &g.matcher {
                HostMatch::Address { host: h, port: p, ips } => {
                    *p == port && (*h == host || request_ips.iter().any(|ip| ips.contains(ip)))
                }
                HostMatch::Domain(d) => host == *d || host.ends_with(&format!(".{d}")),
            })
            .collect();
        if on_host.is_empty() {
            return Decision::Unrestricted;
        }

        // Several services can share one address behind a reverse proxy; the URL base tells them apart.
        let path = url.path();
        let guard = on_host
            .iter()
            .filter(|g| {
                g.base_path.is_empty()
                    || path == g.base_path
                    || path.starts_with(&format!("{}/", g.base_path))
            })
            .max_by_key(|g| g.base_path.len());
        let Some(guard) = guard else {
            let labels: Vec<&str> = on_host.iter().map(|g| g.label.as_str()).collect();
            return Decision::Rejected {
                guard: labels.join(","),
                reason: format!("{path} is outside the base path of every guarded service on this host"),
            };
        };

        let relative = &path[guard.base_path.len()..];
        let relative = if relative.is_empty() { "/" } else { relative };
        let query: Vec<(String, String)> =
            url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        match guard.allow.evaluate(&Candidate { method, path: relative, query: &query, body }) {
            Ok(allowed) => {
                Decision::Allowed { guard: guard.label.clone(), rule: allowed.rule, access: allowed.access }
            }
            Err(reason) => Decision::Rejected { guard: guard.label.clone(), reason },
        }
    }
}
