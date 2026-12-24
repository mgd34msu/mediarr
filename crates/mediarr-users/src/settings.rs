//! The settings of sign-in and of requests, kept as settings sections.

use std::collections::BTreeMap;

use mediarr_core::settings::Section;

use crate::permissions;

/// How the web interface and the API are protected.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethod {
    /// Nobody signs in: every visitor acts as the owner. Only for an installation that is
    /// reachable by nobody else.
    None,
    /// The browser asks for a user name and password (HTTP Basic).
    Basic,
    /// The sign-in page, with a session cookie.
    #[default]
    Forms,
    /// A proxy in front signs people in and names the user in a header.
    External,
    /// The sign-in page sends people to an OpenID Connect provider (single sign-on); the
    /// other ways stay as fallbacks for those the settings allow.
    Oidc,
}

/// Whether addresses on the local network skip signing in.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum AuthRequired {
    #[default]
    Enabled,
    /// Requests from private and loopback addresses, and from the trusted networks, act as
    /// the owner.
    DisabledForLocalAddresses,
    /// Requests from this machine act as the owner.
    DisabledForLocalhost,
}

/// Sign-in: the method, who may sign in how, and what a new user starts with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = AuthSettings)]
pub struct AuthSettings {
    pub method: AuthMethod,
    pub required: AuthRequired,
    /// Further networks (`192.0.2.0/24`) whose addresses count as local when sign-in is not
    /// required for local addresses.
    pub trusted_networks: Vec<String>,
    /// Whether carrier-grade NAT addresses (100.64.0.0/10, as Tailscale uses) count as local
    /// when sign-in is not required for local addresses.
    pub trust_cgnat_addresses: bool,
    /// Addresses (or networks, `10.0.0.0/8`) of the proxies whose forwarded headers are
    /// believed: the client address, the scheme, and with the external method the user.
    pub trusted_proxies: Vec<String>,
    /// The header a trusted proxy names the signed-in user in, with the external method.
    pub external_user_header: String,
    /// Whether a user the proxy names that is not known yet is made, with the default
    /// permissions.
    pub external_create_users: bool,
    /// Sign in with a user name (or email) and password kept here.
    pub local_login: bool,
    /// Sign in with a Plex account that can reach the Plex server set up here.
    pub plex_login: bool,
    /// Sign in with an account of the Jellyfin server set up here.
    pub jellyfin_login: bool,
    /// Sign in with an account of the Emby server set up here.
    pub emby_login: bool,
    /// Whether someone signing in with a media server account not imported yet becomes a
    /// user. Off, only imported users can sign in that way.
    pub new_media_server_users: bool,
    /// Sign in with an OpenID Connect provider (single sign-on) on the sign-in page.
    pub oidc_login: bool,
    /// The provider's issuer (upstream's authority), an `https://` address whose
    /// `/.well-known/openid-configuration` describes it.
    pub oidc_issuer: String,
    pub oidc_client_id: String,
    /// A file to read the client secret from, instead of the one kept here (Bazarr's
    /// `oidc_client_secret_file`).
    pub oidc_client_secret_file: String,
    /// The scopes asked for, separated by spaces or commas; `openid` among them.
    pub oidc_scopes: String,
    /// The address the provider sends people back to. Empty: the application URL followed
    /// by `/api/v1/auth/oidc/callback`.
    pub oidc_redirect_url: String,
    /// Who may sign in: verified email addresses or subjects (`sub`) at the provider. Empty:
    /// anyone whose verified email is that of a user here, or who signed in this way before.
    pub oidc_allowed: Vec<String>,
    /// Whether an allowed person who is not a user yet becomes one, with the default
    /// permissions.
    pub oidc_create_users: bool,
    /// How long a session lasts without being used, in days.
    pub session_days: u32,
    /// The permissions a new user starts with.
    pub default_permissions: i64,
    /// The address of the Jellyfin server that users see (in links to it), when it differs
    /// from the one Mediarr reaches it at.
    pub jellyfin_external_host: String,
    /// Where the sign-in page sends someone who forgot their Jellyfin password; empty for the
    /// Jellyfin server's own page.
    pub jellyfin_forgot_password_url: String,
    /// Whether every user is asked for an email address before they can go on.
    pub user_email_required: bool,
    /// Whether the sign-in page offers to reset a forgotten password by email (when an email
    /// notification can send it).
    pub password_reset: bool,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            method: AuthMethod::Forms,
            required: AuthRequired::Enabled,
            trusted_networks: Vec::new(),
            trust_cgnat_addresses: false,
            trusted_proxies: Vec::new(),
            external_user_header: "Remote-User".into(),
            external_create_users: false,
            local_login: true,
            plex_login: true,
            jellyfin_login: true,
            emby_login: true,
            new_media_server_users: true,
            oidc_login: false,
            oidc_issuer: String::new(),
            oidc_client_id: String::new(),
            oidc_client_secret_file: String::new(),
            oidc_scopes: "openid profile email".into(),
            oidc_redirect_url: String::new(),
            oidc_allowed: Vec::new(),
            oidc_create_users: false,
            session_days: 30,
            default_permissions: permissions::REQUEST | permissions::CREATE_ISSUES | permissions::VIEW_ISSUES,
            jellyfin_external_host: String::new(),
            jellyfin_forgot_password_url: String::new(),
            user_email_required: false,
            password_reset: true,
        }
    }
}

impl AuthSettings {
    /// Whether single sign-on is offered: as the method, or as a way on the sign-in page.
    pub fn oidc_enabled(&self) -> bool {
        self.method == AuthMethod::Oidc || (self.method == AuthMethod::Forms && self.oidc_login)
    }

    /// The scopes asked for.
    pub fn oidc_scope_list(&self) -> Vec<String> {
        let mut scopes: Vec<String> = Vec::new();
        for scope in self.oidc_scopes.split([' ', ',']).map(str::trim).filter(|s| !s.is_empty()) {
            if !scopes.iter().any(|s| s == scope) {
                scopes.push(scope.to_string());
            }
        }
        scopes
    }

    /// What single sign-on needs and does not have, without asking the provider (upstream's
    /// HasOidcSettings and IsOidcAuthoritySecure).
    pub fn check_oidc(&self) -> std::result::Result<(), String> {
        let issuer = self.oidc_issuer.trim();
        let parsed = url::Url::parse(issuer).map_err(|_| "the OIDC issuer is not an address".to_string())?;
        if parsed.scheme() != "https" || parsed.host_str().is_none() {
            return Err("the OIDC issuer must start with https://".into());
        }
        if parsed.query().is_some() || parsed.fragment().is_some() || !parsed.username().is_empty() {
            return Err("the OIDC issuer has no query, fragment or user name in it".into());
        }
        if self.oidc_client_id.trim().is_empty() {
            return Err("single sign-on needs the OIDC client ID".into());
        }
        if !self.oidc_scope_list().iter().any(|s| s == "openid") {
            return Err("the OIDC scopes must include openid".into());
        }
        let redirect = self.oidc_redirect_url.trim();
        if !redirect.is_empty() {
            let parsed = url::Url::parse(redirect)
                .map_err(|_| "the OIDC redirect address is not an address".to_string())?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err("the OIDC redirect address is an http(s) address without a query".into());
            }
            if !parsed.path().ends_with("/api/v1/auth/oidc/callback") {
                return Err("the OIDC redirect address ends with /api/v1/auth/oidc/callback".into());
            }
        }
        if self.oidc_allowed.iter().any(|a| a.trim().is_empty() || a.chars().count() > 300) {
            return Err(
                "each person allowed to sign in is an email address or subject of at most 300 characters"
                    .into(),
            );
        }
        Ok(())
    }
}

/// The client secret of the OpenID Connect provider. Kept apart from [`AuthSettings`] and
/// never given out: the API only says whether one is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AuthSecrets {
    pub oidc_client_secret: String,
}

impl Section for AuthSecrets {
    const KEY: &'static str = "authSecrets";

    fn validate(&self) -> std::result::Result<(), String> {
        if self.oidc_client_secret.chars().count() > 2000 {
            return Err("the client secret must be at most 2000 characters".into());
        }
        Ok(())
    }
}

/// A network an address may be in: an address and how many leading bits count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    pub address: std::net::IpAddr,
    pub bits: u8,
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (address, bits) = match text.split_once('/') {
            Some((address, bits)) => {
                (address.parse::<std::net::IpAddr>().ok()?, Some(bits.parse::<u8>().ok()?))
            }
            None => (text.parse::<std::net::IpAddr>().ok()?, None),
        };
        let max = if address.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(max);
        (bits <= max).then_some(Self { address, bits })
    }

    pub fn contains(&self, address: std::net::IpAddr) -> bool {
        let address = match address {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map(std::net::IpAddr::V4).unwrap_or(address),
            v4 => v4,
        };
        match (self.address, address) {
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(ip)) => {
                let mask = if self.bits == 0 { 0 } else { u32::MAX << (32 - u32::from(self.bits)) };
                u32::from(net) & mask == u32::from(ip) & mask
            }
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(ip)) => {
                let mask = if self.bits == 0 { 0 } else { u128::MAX << (128 - u32::from(self.bits)) };
                u128::from(net) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

/// Whether an address is in the carrier-grade NAT range, 100.64.0.0/10.
pub fn is_cgnat(address: std::net::IpAddr) -> bool {
    let address = match address {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map(std::net::IpAddr::V4).unwrap_or(address),
        v4 => v4,
    };
    matches!(address, std::net::IpAddr::V4(v4) if v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
}

/// Whether an address is on this machine or a private network.
pub fn is_local(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local(std::net::IpAddr::V4(v4)),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
    }
}

impl Section for AuthSettings {
    const KEY: &'static str = "auth";

    fn validate(&self) -> std::result::Result<(), String> {
        for proxy in &self.trusted_proxies {
            if Network::parse(proxy).is_none() {
                return Err(format!("{proxy} is not an address or a network like 192.168.1.0/24"));
            }
        }
        if self.trusted_proxies.len() > 50 {
            return Err("at most 50 trusted proxies".into());
        }
        for network in &self.trusted_networks {
            if Network::parse(network).is_none() {
                return Err(format!("{network} is not an address or a network like 192.168.1.0/24"));
            }
        }
        if self.trusted_networks.len() > 50 {
            return Err("at most 50 trusted networks".into());
        }
        let header = self.external_user_header.trim();
        if header.is_empty()
            || header.len() > 100
            || !header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("the user header is a header name, like Remote-User".into());
        }
        if self.method == AuthMethod::External && self.trusted_proxies.is_empty() {
            return Err(
                "external sign-in believes the user header only from trusted proxies: name the proxy".into(),
            );
        }
        if self.method == AuthMethod::Forms
            && !(self.local_login
                || self.plex_login
                || self.jellyfin_login
                || self.emby_login
                || self.oidc_login)
        {
            return Err("the sign-in page needs at least one way to sign in".into());
        }
        if self.oidc_enabled() {
            self.check_oidc()?;
        }
        if self.oidc_allowed.len() > 200 {
            return Err("at most 200 people allowed to sign in with single sign-on".into());
        }
        if !(1..=3650).contains(&self.session_days) {
            return Err("a session lasts 1 to 3650 days".into());
        }
        if self.default_permissions & !permissions::ALL != 0
            || self.default_permissions & permissions::ADMIN != 0
        {
            return Err("new users cannot start as administrators or with unknown permissions".into());
        }
        for (url, what) in [
            (&self.jellyfin_external_host, "the Jellyfin address users see"),
            (&self.jellyfin_forgot_password_url, "the Jellyfin forgotten password address"),
        ] {
            web_address(url, what)?;
        }
        Ok(())
    }
}

/// How many requests a user may make in a number of days. A limit of 0 is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default, from = "GivenQuota")]
pub struct UserQuotaLimit {
    /// Requests (films, seasons or albums) allowed in the period; 0 for no limit.
    pub limit: u32,
    /// The period, in days.
    pub days: u32,
}

impl Default for UserQuotaLimit {
    fn default() -> Self {
        Self { limit: 0, days: 7 }
    }
}

/// A quota as it is stored or sent.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GivenQuota {
    limit: u32,
    days: u32,
}

impl Default for GivenQuota {
    fn default() -> Self {
        let UserQuotaLimit { limit, days } = UserQuotaLimit::default();
        Self { limit, days }
    }
}

impl From<GivenQuota> for UserQuotaLimit {
    /// A period of no days is accepted only without a limit. It is given the usual length, so
    /// that a limit set later has a period to count over.
    fn from(given: GivenQuota) -> Self {
        let GivenQuota { limit, days } = given;
        if limit == 0 && days == 0 { Self::default() } else { Self { limit, days } }
    }
}

impl UserQuotaLimit {
    pub fn check(&self, what: &str) -> std::result::Result<(), String> {
        if self.limit > 10_000 {
            return Err(format!("the {what} quota is at most 10000"));
        }
        if self.limit > 0 && !(1..=365).contains(&self.days) {
            return Err(format!("the {what} quota counts over 1 to 365 days"));
        }
        Ok(())
    }
}

/// What a request of one media type gets unless the user, a rule or an approver says
/// otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaRequestDefaults {
    /// Whether this media type can be requested.
    pub enabled: bool,
    /// The version the standard request goes to.
    pub version_name: String,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    /// The quality profile, by id, of the version made for the request.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    pub tags: Vec<i64>,
    /// Whether a 4K version can be requested. While it cannot, a copy in 4K on a media server
    /// also fulfils a normal request.
    pub four_k_enabled: bool,
    /// The version a 4K request goes to.
    pub four_k_version_name: String,
    #[schema(required = true)]
    pub four_k_root_folder_id: Option<i64>,
    #[schema(required = true)]
    pub four_k_profile_id: Option<i64>,
    pub four_k_tags: Vec<i64>,
    /// Whether the new title is searched for once it is approved.
    pub search_on_approve: bool,
    /// How many of these one user may request, unless the user has their own limit.
    pub quota: UserQuotaLimit,
}

impl MediaRequestDefaults {
    /// What a media type starts with: it can be requested, in 4K only once that is turned on.
    fn untouched() -> Self {
        Self {
            enabled: true,
            version_name: "Standard".into(),
            four_k_version_name: "4K".into(),
            search_on_approve: true,
            ..Default::default()
        }
    }
}

/// Requests: what each media type gets, and how the flow behaves.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaRequestSettings {
    /// By media type id (`movie`, `series`, `artist`).
    pub media: BTreeMap<String, MediaRequestDefaults>,
    /// Whether a series request takes only the seasons asked for (otherwise every season).
    pub partial_requests: bool,
    /// Whether specials (season 0) can be requested.
    pub allow_specials: bool,
    /// Whether what is already available is hidden from Discover's lists. Search results and
    /// collections show every title, whatever is hidden.
    pub hide_available: bool,
    /// Whether titles on the blocklist are hidden from Discover.
    pub hide_blocklisted: bool,
    /// The region Discover asks for (ISO 3166), empty for the provider's own.
    pub discover_region: String,
    /// The language Discover lists in (ISO 639), empty for the metadata language.
    pub discover_language: String,
    /// The language films and series were made in to list by default; empty for all.
    pub original_language: String,
    /// Days after which a request that is available, declined or failed is removed; 0 keeps
    /// them.
    pub cleanup_days: u32,
    /// Whether titles that are requested (pending or processing) are hidden from Discover.
    pub hide_requested: bool,
    /// The region whose streaming services are shown and listed (ISO 3166), empty for the
    /// Discover region.
    pub streaming_region: String,
    /// Where trailers on YouTube are opened, followed by the video id (for a privacy
    /// front end such as `https://www.youtube-nocookie.com/embed/`); empty for YouTube.
    pub youtube_url: String,
    /// The region the blocklisted keywords task asks for (ISO 3166), independent of Discover.
    pub blocklist_region: String,
    /// The original language the blocklisted keywords task asks for (ISO 639), independent of
    /// Discover.
    pub blocklist_language: String,
    /// Keywords (ids at the metadata provider) whose films and series the blocklisted
    /// keywords task puts on the blocklist.
    pub blocklisted_keywords: Vec<i64>,
    /// How many pages of each list of a keyword the task reads.
    pub blocklisted_keyword_pages: u32,
}

impl Default for MediaRequestSettings {
    fn default() -> Self {
        Self {
            media: ["movie", "series", "artist"]
                .map(|media| (media.to_string(), MediaRequestDefaults::untouched()))
                .into(),
            partial_requests: true,
            allow_specials: false,
            hide_available: false,
            hide_blocklisted: true,
            discover_region: String::new(),
            discover_language: String::new(),
            original_language: String::new(),
            cleanup_days: 0,
            hide_requested: false,
            streaming_region: String::new(),
            youtube_url: String::new(),
            blocklist_region: String::new(),
            blocklist_language: String::new(),
            blocklisted_keywords: Vec::new(),
            blocklisted_keyword_pages: 50,
        }
    }
}

impl MediaRequestSettings {
    /// What requests of a media type get; a type not set up gets plain defaults.
    pub fn of(&self, media_type: &str) -> MediaRequestDefaults {
        self.media.get(media_type).cloned().unwrap_or_else(MediaRequestDefaults::untouched)
    }
}

impl Section for MediaRequestSettings {
    const KEY: &'static str = "requests";

    fn validate(&self) -> std::result::Result<(), String> {
        for (media, defaults) in &self.media {
            for (name, label) in
                [(&defaults.version_name, "version"), (&defaults.four_k_version_name, "4K version")]
            {
                if name.trim().is_empty() || name.chars().count() > 100 {
                    return Err(format!("the {label} name for {media} is 1 to 100 characters"));
                }
            }
            if defaults.four_k_enabled
                && defaults.version_name.trim().eq_ignore_ascii_case(defaults.four_k_version_name.trim())
            {
                return Err(format!("the 4K version of {media} needs a name of its own"));
            }
            defaults.quota.check(media)?;
        }
        if self.discover_region.len() > 2
            || self.discover_language.len() > 10
            || self.original_language.len() > 100
        {
            return Err("give a region as two letters and languages as codes".into());
        }
        if self.cleanup_days > 3650 {
            return Err("requests are kept at most 3650 days".into());
        }
        if self.streaming_region.len() > 2
            || self.blocklist_region.len() > 2
            || self.blocklist_language.len() > 10
        {
            return Err("give a region as two letters and a language as a code".into());
        }
        web_address(&self.youtube_url, "the YouTube address")?;
        if self.blocklisted_keywords.len() > 200 || self.blocklisted_keywords.iter().any(|k| *k <= 0) {
            return Err("give at most 200 keywords, by their ids".into());
        }
        if !(1..=250).contains(&self.blocklisted_keyword_pages) {
            return Err("the blocklisted keywords task reads 1 to 250 pages".into());
        }
        Ok(())
    }
}

/// Fails unless `url` is empty or an http(s) address.
fn web_address(url: &str, what: &str) -> std::result::Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(());
    }
    if url.len() > 500
        || !(url.starts_with("http://") || url.starts_with("https://"))
        || url.contains(char::is_whitespace)
    {
        return Err(format!("{what} is an http or https address"));
    }
    Ok(())
}
