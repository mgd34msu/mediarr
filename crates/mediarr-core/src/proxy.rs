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
        }
    }
}

impl Section for ProxySettings {
    const KEY: &'static str = "proxy";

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
        })
    }
}
