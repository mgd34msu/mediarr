//! The proxy outbound requests go through, when the user sets one (Prowlarr's host proxy
//! settings): HTTP, SOCKS4 or SOCKS5, with hosts that bypass it.

use mediarr_http::{OutboundProxy, ProxyKind};

use crate::settings::Section;

/// The proxy settings.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ProxySettings {
    pub enabled: bool,
    /// `http`, `socks4` or `socks5`.
    #[schema(value_type = String)]
    pub kind: ProxyKind,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// Hosts reached directly, separated by commas: names (`*.example.org` for subdomains),
    /// addresses or networks.
    pub bypass_filter: String,
    /// Whether this machine and private networks are reached directly.
    pub bypass_local_addresses: bool,
    /// An HTTP proxy is reached over TLS (Seerr's `useSsl`).
    pub use_ssl: bool,
}

impl std::fmt::Debug for ProxySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxySettings")
            .field("enabled", &self.enabled)
            .field("kind", &self.kind)
            .field("hostname", &self.hostname)
            .field("port", &self.port)
            .field("bypass_filter", &self.bypass_filter)
            .field("bypass_local_addresses", &self.bypass_local_addresses)
            .field("use_ssl", &self.use_ssl)
            .finish_non_exhaustive()
    }
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: ProxyKind::Http,
            hostname: String::new(),
            port: 8080,
            username: String::new(),
            password: String::new(),
            bypass_filter: String::new(),
            bypass_local_addresses: true,
            use_ssl: false,
        }
    }
}

impl Section for ProxySettings {
    const KEY: &'static str = "proxy";
    const SECRETS: &'static [&'static str] = &["password"];

    fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        let host = self.hostname.trim();
        if host.is_empty()
            || host.contains("://")
            || host.contains('/')
            || host.chars().any(char::is_whitespace)
        {
            return Err("the proxy hostname must be a host name or address, without a scheme or path".into());
        }
        if self.port == 0 {
            return Err("the proxy port is 1 to 65535".into());
        }
        if self.bypass_filter.len() > 2000 {
            return Err("the bypass list is at most 2000 characters".into());
        }
        Ok(())
    }
}

impl ProxySettings {
    /// The proxy to send through, when one is enabled.
    pub fn outbound(&self) -> Option<OutboundProxy> {
        if !self.enabled || self.hostname.trim().is_empty() || self.port == 0 {
            return None;
        }
        Some(OutboundProxy {
            kind: self.kind,
            host: self.hostname.trim().to_string(),
            port: self.port,
            username: Some(self.username.clone()).filter(|u| !u.trim().is_empty()),
            password: Some(self.password.clone()).filter(|p| !p.is_empty()),
            bypass: self
                .bypass_filter
                .split([',', ';'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            bypass_local: self.bypass_local_addresses,
            use_ssl: self.use_ssl,
        })
    }
}

/// How requests go out (Seerr's network settings): the address family tried first, the DNS
/// cache, and the timeout of calls to outside APIs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct NetworkSettings {
    /// Try IPv4 addresses before IPv6 ones.
    pub force_ipv4_first: bool,
    /// Seconds a call to a metadata provider or for artwork may take.
    pub api_request_timeout_secs: u32,
    /// Keep name lookups for longer or shorter than the minute the guard keeps them.
    pub dns_cache_enabled: bool,
    /// Seconds a lookup is kept at least, with the DNS cache on.
    pub dns_cache_min_ttl_secs: u32,
    /// Seconds a lookup is kept at most, with the DNS cache on; -1 for no limit.
    pub dns_cache_max_ttl_secs: i64,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            force_ipv4_first: false,
            api_request_timeout_secs: 30,
            dns_cache_enabled: false,
            dns_cache_min_ttl_secs: 0,
            dns_cache_max_ttl_secs: -1,
        }
    }
}

impl Section for NetworkSettings {
    const KEY: &'static str = "network";

    fn validate(&self) -> Result<(), String> {
        if !(1..=600).contains(&self.api_request_timeout_secs) {
            return Err("the API request timeout is 1 to 600 seconds".into());
        }
        if self.dns_cache_min_ttl_secs > 86_400 {
            return Err("the shortest time a lookup is kept is at most a day (86400 seconds)".into());
        }
        if self.dns_cache_max_ttl_secs < -1 || self.dns_cache_max_ttl_secs > 86_400 {
            return Err("the longest time a lookup is kept is -1 (no limit) or 0 to 86400 seconds".into());
        }
        if self.dns_cache_max_ttl_secs >= 0
            && i64::from(self.dns_cache_min_ttl_secs) > self.dns_cache_max_ttl_secs
        {
            return Err("the shortest time a lookup is kept is above the longest".into());
        }
        Ok(())
    }
}

impl NetworkSettings {
    /// The options as the HTTP clients take them.
    pub fn options(&self) -> mediarr_http::NetworkOptions {
        mediarr_http::NetworkOptions {
            force_ipv4_first: self.force_ipv4_first,
            dns_cache: self.dns_cache_enabled.then(|| mediarr_http::DnsCacheBounds {
                min_ttl: std::time::Duration::from_secs(u64::from(self.dns_cache_min_ttl_secs)),
                max_ttl: u64::try_from(self.dns_cache_max_ttl_secs).ok().map(std::time::Duration::from_secs),
            }),
            api_request_timeout: Some(std::time::Duration::from_secs(u64::from(
                self.api_request_timeout_secs,
            ))),
        }
    }
}
