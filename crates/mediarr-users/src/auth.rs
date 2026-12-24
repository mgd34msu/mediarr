//! Signing in: who a request comes from, sessions, API keys, the first owner, and signing in
//! with a password, a Plex account, or a Jellyfin or Emby account.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use chrono::Utc;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, ExprTrait, QueryFilter, QueryOrder};
use mediarr_mediaservers::model::{MediaServerAccount, MediaServerKind};

use crate::crypto;
use crate::entity::{api_key, session, user};
use crate::error::{Error, Result};
use crate::model::{
    AuthLocalLogin, AuthMediaServerLogin, AuthPlexPin, AuthSessionView, AuthSetup, AuthStatus,
    UserApiKeyCreated, UserApiKeyView, UserType,
};
use crate::permissions;
use crate::service::{Identity, Users};
use crate::settings::{AuthMethod, AuthRequired, Network, is_local};

/// How long checked Basic credentials are believed without checking the password again.
const BASIC_CACHE: Duration = Duration::from_secs(300);
/// Failed sign-ins from one address before it has to wait.
const MAX_FAILURES: u32 = 10;
/// How long the failures of an address are remembered.
const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
/// How long a Plex PIN can be used.
pub(crate) const PIN_LIFETIME: Duration = Duration::from_secs(15 * 60);
/// A session not remembered lasts this long without use.
const SHORT_SESSION_HOURS: i64 = 12;

/// Serialises first-owner creation within the process. Every first-run path checks that no
/// account exists yet and then inserts an owner; without this lock two simultaneous first-run
/// requests could each see an empty user table and each become an owner.
static FIRST_OWNER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a request to the server carries that can say who sends it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    /// `X-Api-Key`, or the `apikey` query parameter.
    pub api_key: Option<String>,
    /// The session cookie.
    pub session: Option<String>,
    /// HTTP Basic user name and password.
    pub basic: Option<(String, String)>,
    /// The value of the configured user header.
    pub external_user: Option<String>,
    /// The address the connection comes from.
    pub peer: Option<IpAddr>,
    /// `X-Forwarded-For`.
    pub forwarded_for: Option<String>,
}

/// A session that was just made, to be set as the cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub identity: Identity,
    /// The cookie's value.
    pub token: String,
    /// How long the browser keeps the cookie; none for a cookie that ends with the browser.
    pub max_age: Option<Duration>,
}

/// About the browser that signs in, kept with its session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientInfo {
    pub address: Option<IpAddr>,
    pub user_agent: Option<String>,
}

pub(crate) fn username_key(name: &str) -> String {
    mediarr_core::text::id_key(name)
}

/// One `X-Forwarded-For` entry as an address, accepting the forms proxies write: a bare IPv4
/// or IPv6 address, `ipv4:port`, and `[ipv6]` or `[ipv6]:port`. Anything else (an obscured
/// address such as `unknown`, or garbage) is read as no address at all.
fn parse_forwarded_address(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    if let Some(rest) = entry.strip_prefix('[') {
        let (address, after) = rest.split_once(']')?;
        if !(after.is_empty() || after.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok())) {
            return None;
        }
        return address.parse().ok();
    }
    if let Ok(address) = entry.parse::<IpAddr>() {
        return Some(address);
    }
    match entry.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host.parse().ok(),
        _ => None,
    }
}

impl Users {
    /// Whether `address` is one of the trusted proxies.
    pub fn trusted_proxy(&self, address: Option<IpAddr>) -> bool {
        let Some(address) = address else { return false };
        self.auth_settings()
            .trusted_proxies
            .iter()
            .filter_map(|p| Network::parse(p))
            .any(|net| net.contains(address))
    }

    /// The address of the client: the connection's, or, when that is a trusted proxy, the
    /// last address the proxies name that is not one of them.
    ///
    /// The chain is read from the proxy nearest to us backwards. An entry we cannot read means
    /// the client's address is unknown: we stop there rather than reach past it to an address
    /// the client could have forged, and rather than fall back to the proxy's own address,
    /// which would make an outside visitor look local.
    pub fn client_address(&self, peer: Option<IpAddr>, forwarded_for: Option<&str>) -> Option<IpAddr> {
        if !self.trusted_proxy(peer) {
            return peer;
        }
        let Some(forwarded) = forwarded_for else { return peer };
        for part in forwarded.rsplit(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            // An entry we cannot read yields None, ending the search here.
            let address = parse_forwarded_address(part)?;
            if !self.trusted_proxy(Some(address)) {
                return Some(address);
            }
        }
        // Every named address is a trusted proxy: the request came through them only, so the
        // nearest peer is as close to a client as there is.
        peer
    }

    /// Who sends a request, if anyone the server knows. Credentials that are given but not
    /// accepted (a wrong API key, a wrong password) are an error, not an unknown visitor.
    pub async fn authenticate(&self, credentials: &Credentials) -> Result<Option<Identity>> {
        if let Some(key) = credentials.api_key.as_deref().filter(|k| !k.is_empty()) {
            return self.by_api_key(key).await.map(Some);
        }
        if let Some(token) = credentials.session.as_deref().filter(|t| !t.is_empty())
            && let Some(identity) = self.by_session(token).await?
        {
            return Ok(Some(identity));
        }
        let settings = self.auth_settings();
        match settings.method {
            AuthMethod::External => {
                if self.trusted_proxy(credentials.peer)
                    && let Some(name) =
                        credentials.external_user.as_deref().map(str::trim).filter(|n| !n.is_empty())
                {
                    return self.by_external(name, settings.external_create_users).await;
                }
            }
            AuthMethod::Basic => {
                if let Some((name, password)) = &credentials.basic {
                    let address = self.client_address(credentials.peer, credentials.forwarded_for.as_deref());
                    return self.by_basic(name, password, address).await.map(Some);
                }
            }
            AuthMethod::None => return self.as_owner("none").await,
            AuthMethod::Forms | AuthMethod::Oidc => {}
        }
        let address = self.client_address(credentials.peer, credentials.forwarded_for.as_deref());
        let waived = match (settings.required, address) {
            (AuthRequired::Enabled, _) | (_, None) => false,
            (AuthRequired::DisabledForLocalhost, Some(address)) => {
                address.is_loopback() || address.to_canonical().is_loopback()
            }
            (AuthRequired::DisabledForLocalAddresses, Some(address)) => {
                is_local(address)
                    || (settings.trust_cgnat_addresses && crate::settings::is_cgnat(address))
                    || settings
                        .trusted_networks
                        .iter()
                        .filter_map(|network| crate::settings::Network::parse(network))
                        .any(|network| network.contains(address))
            }
        };
        if waived {
            return self.as_owner("local").await;
        }
        Ok(None)
    }

    async fn as_owner(&self, via: &'static str) -> Result<Option<Identity>> {
        Ok(self.owner().await?.map(|user| Identity { user, via, session: None }))
    }

    pub(crate) fn usable(row: user::Model) -> Result<user::Model> {
        if row.disabled {
            return Err(Error::Unauthorized(format!("the account {} is disabled", row.username)));
        }
        Ok(row)
    }

    /// The single account that holds this email address, or `None`. Two accounts must never
    /// share an address; should a database that predates that rule hold duplicates, this
    /// refuses rather than reset, sign in or link whichever row the engine returned first.
    pub(crate) async fn user_by_email(&self, email: &str) -> Result<Option<user::Model>> {
        let key = username_key(email);
        let mut rows = user::Entity::find()
            .filter(user::Column::EmailKey.eq(key))
            .order_by_asc(user::Column::Id)
            .all(self.conn())
            .await?;
        if rows.len() > 1 {
            return Err(Error::conflict(
                "more than one account has this email address; ask an administrator to resolve it",
            ));
        }
        Ok(rows.pop())
    }

    async fn by_api_key(&self, key: &str) -> Result<Identity> {
        let hash = crypto::digest(key.trim());
        let Some(row) =
            api_key::Entity::find().filter(api_key::Column::KeyHash.eq(hash)).one(self.conn()).await?
        else {
            return Err(Error::Unauthorized("the API key is not known".into()));
        };
        let user = Self::usable(self.user_row(row.user_id).await?)?;
        let stale = row.last_used_at.is_none_or(|at| Utc::now() - at > chrono::Duration::minutes(10));
        if stale {
            let mut active: api_key::ActiveModel = row.into();
            active.last_used_at = Set(Some(mediarr_db::now()));
            active.update(self.conn()).await?;
        }
        Ok(Identity { user, via: "apiKey", session: None })
    }

    async fn by_session(&self, token: &str) -> Result<Option<Identity>> {
        let id = crypto::digest(token);
        let Some(row) = session::Entity::find_by_id(id.clone()).one(self.conn()).await? else {
            return Ok(None);
        };
        let now = Utc::now();
        if row.expires_at <= now {
            session::Entity::delete_by_id(id).exec(self.conn()).await?;
            return Ok(None);
        }
        let Some(user) =
            user::Entity::find_by_id(row.user_id).one(self.conn()).await?.filter(|u| !u.disabled)
        else {
            return Ok(None);
        };
        if now - row.last_seen_at > chrono::Duration::minutes(5) {
            let lifetime = row.expires_at - row.last_seen_at;
            let mut active: session::ActiveModel = row.into();
            active.last_seen_at = Set(now);
            active.expires_at = Set(now + lifetime);
            active.update(self.conn()).await?;
        }
        Ok(Some(Identity { user, via: "session", session: Some(id) }))
    }

    /// For a browser session kept across visits (a "remember me" sign-in), how long its cookie
    /// should still live: the session's own remaining life, so the cookie can be re-sent with a
    /// `Max-Age` that keeps pace with the session as each visit extends it. `None` for a short,
    /// browser-session cookie, for a caller not recognised by a session, or for a session that
    /// is gone; none of those gets a `Max-Age`.
    pub async fn session_max_age(&self, identity: &Identity) -> Result<Option<Duration>> {
        let Some(id) = identity.session.as_deref() else {
            return Ok(None);
        };
        let Some(row) = session::Entity::find_by_id(id.to_string()).one(self.conn()).await? else {
            return Ok(None);
        };
        // A session not remembered lasts SHORT_SESSION_HOURS and stays a session cookie; a
        // remembered one lasts at least a day. The life chosen at sign-in is kept as the session
        // is extended, so the two never overlap and the length tells them apart.
        if row.expires_at - row.last_seen_at <= chrono::Duration::hours(SHORT_SESSION_HOURS) {
            return Ok(None);
        }
        Ok((row.expires_at - Utc::now()).to_std().ok())
    }

    async fn by_external(&self, name: &str, create: bool) -> Result<Option<Identity>> {
        // The identifier a trusted proxy sends is matched against the user name first, which is
        // unique, and only then against the email address, and that only when exactly one
        // account carries it. Matching both at once with `.one()` could sign the visitor in as
        // whichever account the engine happened to return first, since two accounts may share an
        // email and the same key may be one account's name and another's address.
        let found = match user::Entity::find()
            .filter(user::Column::UsernameKey.eq(username_key(name)))
            .one(self.conn())
            .await?
        {
            Some(row) => Some(row),
            None => self.user_by_email(name).await?,
        };
        let user = match found {
            Some(row) => Self::usable(row)?,
            None if create => {
                let permissions = self.auth_settings().default_permissions;
                // Hold the lock across the count check and the insert so the first account made
                // this way becomes the one owner even under simultaneous first-run requests.
                let _first = FIRST_OWNER.lock().await;
                let owner = self.user_count().await? == 0;
                self.insert_user(NewUser {
                    username: name.to_string(),
                    user_type: UserType::Local,
                    permissions,
                    owner,
                    ..NewUser::default()
                })
                .await?
            }
            None => return Err(Error::Unauthorized(format!("{name} is not a user here"))),
        };
        Ok(Some(Identity { user, via: "external", session: None }))
    }

    async fn by_basic(&self, name: &str, password: &str, address: Option<IpAddr>) -> Result<Identity> {
        let cache_key = crypto::digest(&format!("{name}\u{0}{password}"));
        let cached = {
            let cache = self.inner.basic.lock().unwrap_or_else(|e| e.into_inner());
            cache.get(&cache_key).filter(|(_, at)| at.elapsed() < BASIC_CACHE).map(|(id, _)| *id)
        };
        if let Some(id) = cached {
            let user = Self::usable(self.user_row(id).await?)?;
            return Ok(Identity { user, via: "basic", session: None });
        }
        let user = self.check_password(name, password, address).await?;
        let mut cache = self.inner.basic.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, (_, at)| at.elapsed() < BASIC_CACHE);
        cache.insert(cache_key, (user.id, Instant::now()));
        Ok(Identity { user, via: "basic", session: None })
    }

    pub(crate) fn throttled(&self, address: Option<IpAddr>) -> Result<()> {
        let Some(address) = address else { return Ok(()) };
        let failures = self.inner.failures.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((count, since)) = failures.get(&address.to_string())
            && *count >= MAX_FAILURES
            && since.elapsed() < FAILURE_WINDOW
        {
            let wait = (FAILURE_WINDOW - since.elapsed()).as_secs().div_ceil(60);
            return Err(Error::Unauthorized(format!(
                "too many failed sign-ins; try again in {wait} minutes"
            )));
        }
        Ok(())
    }

    pub(crate) fn failed(&self, address: Option<IpAddr>) {
        let Some(address) = address else { return };
        let mut failures = self.inner.failures.lock().unwrap_or_else(|e| e.into_inner());
        failures.retain(|_, (_, since)| since.elapsed() < FAILURE_WINDOW);
        let entry = failures.entry(address.to_string()).or_insert((0, Instant::now()));
        entry.0 += 1;
    }

    pub(crate) fn succeeded(&self, address: Option<IpAddr>) {
        if let Some(address) = address {
            self.inner.failures.lock().unwrap_or_else(|e| e.into_inner()).remove(&address.to_string());
        }
    }

    /// The user a name (or email) and password belong to.
    async fn check_password(
        &self,
        name: &str,
        password: &str,
        address: Option<IpAddr>,
    ) -> Result<user::Model> {
        self.throttled(address)?;
        let key = username_key(name);
        let found = user::Entity::find()
            .filter(user::Column::UsernameKey.eq(key.clone()).or(user::Column::EmailKey.eq(key)))
            .order_by_asc(user::Column::Id)
            .all(self.conn())
            .await?;
        let matched = found.into_iter().find(|row| {
            row.password_hash.as_deref().is_some_and(|hash| crypto::verify_password(password, hash))
        });
        match matched {
            Some(row) => {
                self.succeeded(address);
                Self::usable(row)
            }
            None => {
                self.failed(address);
                Err(Error::Unauthorized("the user name or password is wrong".into()))
            }
        }
    }

    /// Makes a session for a user who just proved who they are.
    pub(crate) async fn start_session(
        &self,
        user: user::Model,
        method: &str,
        remember: bool,
        client: &ClientInfo,
    ) -> Result<SignedIn> {
        let token = crypto::token(32)?;
        let id = crypto::digest(&token);
        let now = Utc::now();
        let days = i64::from(self.auth_settings().session_days);
        let lifetime = if remember {
            chrono::Duration::days(days)
        } else {
            chrono::Duration::hours(SHORT_SESSION_HOURS)
        };
        session::ActiveModel {
            id: Set(id.clone()),
            user_id: Set(user.id),
            method: Set(method.to_string()),
            user_agent: Set(client.user_agent.as_ref().map(|agent| agent.chars().take(300).collect())),
            address: Set(client.address.map(|a| a.to_string())),
            created_at: Set(now),
            last_seen_at: Set(now),
            expires_at: Set(now + lifetime),
        }
        .insert(self.conn())
        .await?;
        let mut active: user::ActiveModel = user.into();
        active.last_login_at = Set(Some(now));
        let user = active.update(self.conn()).await?;
        tracing::info!(user = %user.username, method, "signed in");
        Ok(SignedIn {
            identity: Identity { user, via: "session", session: Some(id) },
            token,
            max_age: remember.then(|| Duration::from_secs(u64::try_from(days).unwrap_or(30) * 86_400)),
        })
    }

    /// What the sign-in page shows.
    pub async fn status(&self, signed_in: bool) -> Result<AuthStatus> {
        let settings = self.auth_settings();
        let servers = self.servers().ok();
        let mut plex = false;
        let mut jellyfin = None;
        let mut emby = None;
        if let Some(servers) = servers {
            // Offer Plex sign-in when it can work: a Plex server is set up, or the owner's own
            // account is a Plex one and so may sign in even without a server here.
            plex = settings.plex_login
                && (servers.first_of_kind(MediaServerKind::Plex).await?.is_some()
                    || self.owner_is_plex().await?);
            if settings.jellyfin_login {
                jellyfin = servers.first_of_kind(MediaServerKind::Jellyfin).await?.map(|row| row.name);
            }
            if settings.emby_login {
                emby = servers.first_of_kind(MediaServerKind::Emby).await?.map(|row| row.name);
            }
        }
        let setup_required = self.user_count().await? == 0;
        let ui = self.inner.core.settings().get::<mediarr_core::ui::UiSettings>();
        let requests = self.request_settings();
        Ok(AuthStatus {
            setup_required,
            method: settings.method,
            local_login: settings.local_login || setup_required,
            plex_login: plex || setup_required,
            oidc_login: !setup_required && settings.oidc_enabled() && settings.check_oidc().is_ok(),
            quick_connect: jellyfin.is_some(),
            jellyfin_server: jellyfin,
            emby_server: emby,
            signed_in,
            ui_language: ui.ui_language,
            // The installation's name is kept under Host settings; the sign-in page shows it as
            // its heading, matching the browser tab and notifications.
            application_title: self
                .inner
                .core
                .settings()
                .get::<mediarr_core::host::HostSettings>()
                .instance_name()
                .to_string(),
            // The server knows whether mail can be sent; it fills these in.
            password_reset: settings.password_reset,
            email_enabled: false,
            user_email_required: settings.user_email_required,
            jellyfin_external_host: settings.jellyfin_external_host.clone(),
            jellyfin_forgot_password_url: settings.jellyfin_forgot_password_url.clone(),
            enable_push_registration: false,
            vapid_public: String::new(),
            hide_requested: requests.hide_requested,
            streaming_region: requests.streaming_region,
            youtube_url: requests.youtube_url,
        })
    }

    /// Makes the owner on first run and signs them in.
    pub async fn setup(&self, input: AuthSetup, client: &ClientInfo) -> Result<SignedIn> {
        // The owner names their own account here, so the name must meet the same rule as any
        // other; `free_username` would otherwise turn an empty name into "user" unannounced.
        check_username(input.username.trim())?;
        crypto::check_password(&input.password)?;
        let hash = crypto::hash_password(&input.password)?;
        let user = self
            .insert_first_owner(NewUser {
                username: input.username,
                email: input.email,
                user_type: UserType::Local,
                password_hash: Some(hash),
                ..NewUser::default()
            })
            .await?;
        self.start_session(user, "local", true, client).await
    }

    /// Signs in with a user name or email and password.
    pub async fn login_local(&self, input: AuthLocalLogin, client: &ClientInfo) -> Result<SignedIn> {
        let settings = self.auth_settings();
        let user = self.check_password(&input.username, &input.password, client.address).await?;
        // The owner can always sign in with their password, so that turning local sign-in
        // off cannot lock everyone out.
        if !settings.local_login && !user.is_owner {
            return Err(Error::Unauthorized("signing in with a password is turned off".into()));
        }
        self.start_session(user, "local", input.remember, client).await
    }

    /// Whether the owner's own account is a Plex account. Such an owner may be left without a
    /// Plex server set up here, for example after a migration that brought none, and is exempt
    /// from the Plex access check, so the Plex sign-in must still be offered to them.
    async fn owner_is_plex(&self) -> Result<bool> {
        Ok(self.owner().await?.is_some_and(|owner| owner.plex_id.is_some()))
    }

    /// A Plex PIN to send the visitor to plex.tv with.
    pub async fn plex_pin(&self) -> Result<AuthPlexPin> {
        let setup = self.user_count().await? == 0;
        let servers = self.servers()?;
        if !setup {
            if !self.auth_settings().plex_login {
                return Err(Error::forbidden("signing in with Plex is turned off"));
            }
            // Outside first-run setup a Plex account signs in against a Plex server set up here,
            // which checks its access. The exception is an owner whose own account is a Plex
            // one and who has no server here: they are exempt from that check, so the sign-in
            // is still offered.
            if servers.first_of_kind(MediaServerKind::Plex).await?.is_none() && !self.owner_is_plex().await? {
                return Err(Error::forbidden("no Plex server is set up, so Plex accounts cannot sign in"));
            }
        }
        let pin = servers.plex_tv()?.create_pin().await?;
        let mut pins = self.inner.pins.lock().unwrap_or_else(|e| e.into_inner());
        pins.retain(|_, at| at.elapsed() < PIN_LIFETIME);
        if pins.len() > 1000 {
            return Err(Error::Unavailable("too many Plex sign-ins are under way; try again shortly".into()));
        }
        pins.insert(pin.id, Instant::now());
        Ok(AuthPlexPin { id: pin.id, code: pin.code, auth_url: pin.auth_url })
    }

    /// Signs in with the Plex account that claimed `pin_id`. None while the visitor has not
    /// finished at plex.tv.
    pub async fn login_plex(
        &self,
        pin_id: i64,
        remember: bool,
        client: &ClientInfo,
    ) -> Result<Option<SignedIn>> {
        self.throttled(client.address)?;
        let known = {
            let pins = self.inner.pins.lock().unwrap_or_else(|e| e.into_inner());
            pins.get(&pin_id).is_some_and(|at| at.elapsed() < PIN_LIFETIME)
        };
        if !known {
            return Err(Error::Unauthorized("the Plex sign-in has expired; start again".into()));
        }
        let servers = self.servers()?;
        let plex_tv = servers.plex_tv()?;
        let Some(token) = plex_tv.check_pin(pin_id).await? else { return Ok(None) };
        self.inner.pins.lock().unwrap_or_else(|e| e.into_inner()).remove(&pin_id);
        let account = plex_tv.account(&token).await?;
        let found = user::Entity::find()
            .filter(user::Column::PlexId.eq(account.external_id.clone()))
            .one(self.conn())
            .await?;
        let setup = self.user_count().await? == 0;
        // Whether a Plex server is set up is checked per account below: a non-owner must reach
        // one (plex_access), while the owner is exempt, so that an owner whose own account is a
        // Plex one can still sign in when no Plex server was imported.
        let user = match found {
            Some(row) => {
                let row = Self::usable(row)?;
                if !row.is_owner {
                    self.plex_access(&token).await?;
                }
                row
            }
            None if setup => {
                self.insert_first_owner(NewUser {
                    username: account.name.clone(),
                    email: account.email.clone(),
                    avatar: account.avatar.clone(),
                    user_type: UserType::Plex,
                    plex: Some((account.external_id.clone(), account.name.clone(), token.clone())),
                    ..NewUser::default()
                })
                .await?
            }
            None => {
                let settings = self.auth_settings();
                if !settings.plex_login {
                    return Err(Error::forbidden("signing in with Plex is turned off"));
                }
                if let Some(email) = account.email.as_deref() {
                    // A user made here with the same email takes the Plex account on.
                    if let Some(row) = self.user_by_email(email).await? {
                        if row.is_owner {
                            // The owner is never adopted by a plex.tv email match: an account
                            // that merely carries the owner's address, without proven access to
                            // the Plex server, must not become the owner. The owner links Plex
                            // from their own account while signed in.
                            return Err(Error::forbidden(
                                "this Plex account cannot sign in as the owner; link it from the owner's account",
                            ));
                        }
                        let row = Self::usable(row)?;
                        self.plex_access(&token).await?;
                        let mut active: user::ActiveModel = row.into();
                        active.plex_id = Set(Some(account.external_id.clone()));
                        active.plex_username = Set(Some(account.name.clone()));
                        active.plex_token = Set(Some(self.core().tokens().seal(&token).await?));
                        let row = active.update(self.conn()).await?;
                        return self.start_session(row, "plex", remember, client).await.map(Some);
                    }
                }
                if !settings.new_media_server_users {
                    self.failed(client.address);
                    return Err(Error::Unauthorized(format!(
                        "{} is not a user here; ask to be imported",
                        account.name
                    )));
                }
                self.plex_access(&token).await?;
                self.insert_user(NewUser {
                    username: account.name.clone(),
                    email: account.email.clone(),
                    avatar: account.avatar.clone(),
                    user_type: UserType::Plex,
                    plex: Some((account.external_id.clone(), account.name.clone(), token.clone())),
                    permissions: settings.default_permissions,
                    ..NewUser::default()
                })
                .await?
            }
        };
        let mut active: user::ActiveModel = user.into();
        active.plex_token = Set(Some(self.core().tokens().seal(&token).await?));
        active.plex_username = Set(Some(account.name.clone()));
        if account.avatar.is_some() {
            active.avatar = Set(account.avatar.clone());
        }
        let user = active.update(self.conn()).await?;
        self.start_session(user, "plex", remember, client).await.map(Some)
    }

    /// Fails unless the Plex account can reach the Plex server set up here.
    async fn plex_access(&self, token: &str) -> Result<()> {
        let servers = self.servers()?;
        let Some(server) = servers.first_of_kind(MediaServerKind::Plex).await? else {
            return Err(Error::forbidden("no Plex server is set up, so Plex accounts cannot sign in"));
        };
        let Some(machine) = server.server_id.as_deref() else {
            return Err(Error::Unavailable(format!(
                "{} has not been reached yet; test it in the media server settings",
                server.name
            )));
        };
        if servers.plex_tv()?.has_server(token, machine).await? {
            Ok(())
        } else {
            Err(Error::forbidden(format!("this Plex account has no access to {}", server.name)))
        }
    }

    /// Signs in with an account of the Jellyfin or Emby server set up here.
    pub async fn login_media_server(
        &self,
        kind: MediaServerKind,
        input: AuthMediaServerLogin,
        client: &ClientInfo,
    ) -> Result<SignedIn> {
        self.throttled(client.address)?;
        let client_api = self.media_server_login_client(kind).await?;
        let signed = match client_api.authenticate(input.username.trim(), &input.password).await {
            Ok(signed) => signed,
            Err(mediarr_mediaservers::Error::Authentication { .. }) => {
                self.failed(client.address);
                return Err(Error::Unauthorized("the user name or password is wrong".into()));
            }
            Err(error) => return Err(error.into()),
        };
        self.media_server_session(kind, signed.account, input.remember, client).await
    }

    /// Fails unless signing in with an account of a server of `kind` is on (or no one exists
    /// yet), and gives the client of that server.
    pub(crate) async fn media_server_login_client(
        &self,
        kind: MediaServerKind,
    ) -> Result<mediarr_mediaservers::jellyfin::Jellyfin> {
        let settings = self.auth_settings();
        let enabled = match kind {
            MediaServerKind::Jellyfin => settings.jellyfin_login,
            MediaServerKind::Emby => settings.emby_login,
            MediaServerKind::Plex => false,
        };
        let setup = self.user_count().await? == 0;
        if !enabled && !setup {
            return Err(Error::forbidden(format!("signing in with {} is turned off", kind.label())));
        }
        let servers = self.servers()?;
        let Some(server) = servers.first_of_kind(kind).await? else {
            return Err(Error::forbidden(format!("no {} server is set up", kind.label())));
        };
        Ok(servers.jellyfin_of(&server)?)
    }

    /// Starts the session of an account a Jellyfin or Emby server vouched for, making its user
    /// when the settings allow.
    pub(crate) async fn media_server_session(
        &self,
        kind: MediaServerKind,
        account: MediaServerAccount,
        remember: bool,
        client: &ClientInfo,
    ) -> Result<SignedIn> {
        let settings = self.auth_settings();
        let setup = self.user_count().await? == 0;
        let found = user::Entity::find()
            .filter(user::Column::MediaServerKind.eq(kind.as_str()))
            .filter(user::Column::MediaServerUserId.eq(account.external_id.clone()))
            .one(self.conn())
            .await?;
        let user = match found {
            Some(row) => Self::usable(row)?,
            None if setup => self.insert_media_server_user(kind, &account, permissions::ADMIN, true).await?,
            None if settings.new_media_server_users => {
                self.insert_media_server_user(kind, &account, settings.default_permissions, false).await?
            }
            None => {
                self.failed(client.address);
                return Err(Error::Unauthorized(format!(
                    "{} is not a user here; ask to be imported",
                    account.name
                )));
            }
        };
        self.succeeded(client.address);
        let mut active: user::ActiveModel = user.into();
        active.media_server_username = Set(Some(account.name.clone()));
        if account.avatar.is_some() {
            active.avatar = Set(account.avatar.clone());
        }
        let user = active.update(self.conn()).await?;
        self.start_session(user, kind.as_str(), remember, client).await
    }

    pub(crate) async fn insert_media_server_user(
        &self,
        kind: MediaServerKind,
        account: &MediaServerAccount,
        permissions: i64,
        owner: bool,
    ) -> Result<user::Model> {
        let new = NewUser {
            username: account.name.clone(),
            email: account.email.clone(),
            avatar: account.avatar.clone(),
            user_type: match kind {
                MediaServerKind::Plex => UserType::Plex,
                MediaServerKind::Jellyfin => UserType::Jellyfin,
                MediaServerKind::Emby => UserType::Emby,
            },
            media_server: Some((
                kind.as_str().to_string(),
                account.external_id.clone(),
                account.name.clone(),
            )),
            permissions,
            owner,
            ..NewUser::default()
        };
        if owner { self.insert_first_owner(new).await } else { self.insert_user(new).await }
    }

    /// Ends a session.
    pub async fn logout(&self, identity: &Identity) -> Result<()> {
        if let Some(id) = &identity.session {
            session::Entity::delete_by_id(id.clone()).exec(self.conn()).await?;
        }
        Ok(())
    }

    /// The sessions of a user.
    pub async fn sessions(&self, user_id: i64, current: Option<&str>) -> Result<Vec<AuthSessionView>> {
        let now = Utc::now();
        Ok(session::Entity::find()
            .filter(session::Column::UserId.eq(user_id))
            .order_by_desc(session::Column::LastSeenAt)
            .all(self.conn())
            .await?
            .into_iter()
            .filter(|row| row.expires_at > now)
            .map(|row| AuthSessionView {
                id: row.id[..16].to_string(),
                current: current == Some(row.id.as_str()),
                method: row.method,
                user_agent: row.user_agent,
                address: row.address,
                created_at: row.created_at,
                last_seen_at: row.last_seen_at,
                expires_at: row.expires_at,
            })
            .collect())
    }

    /// Ends a session of a user, named by the start of its id.
    pub async fn revoke_session(&self, user_id: i64, prefix: &str) -> Result<()> {
        if prefix.len() < 16 {
            return Err(Error::invalid("name the session by its id as listed"));
        }
        let rows =
            session::Entity::find().filter(session::Column::UserId.eq(user_id)).all(self.conn()).await?;
        let Some(row) = rows.into_iter().find(|row| row.id.starts_with(prefix)) else {
            return Err(Error::not_found(format!("session {prefix}")));
        };
        session::Entity::delete_by_id(row.id).exec(self.conn()).await?;
        Ok(())
    }

    /// Ends every session of a user but `keep`.
    pub async fn revoke_sessions(&self, user_id: i64, keep: Option<&str>) -> Result<u64> {
        let mut query = session::Entity::delete_many().filter(session::Column::UserId.eq(user_id));
        if let Some(keep) = keep {
            query = query.filter(session::Column::Id.ne(keep.to_string()));
        }
        Ok(query.exec(self.conn()).await?.rows_affected)
    }

    /// Removes sessions that ended.
    pub async fn prune_sessions(&self) -> Result<u64> {
        Ok(session::Entity::delete_many()
            .filter(session::Column::ExpiresAt.lt(Utc::now()))
            .exec(self.conn())
            .await?
            .rows_affected)
    }

    pub async fn api_keys(&self, user_id: i64) -> Result<Vec<UserApiKeyView>> {
        Ok(api_key::Entity::find()
            .filter(api_key::Column::UserId.eq(user_id))
            .order_by_asc(api_key::Column::Id)
            .all(self.conn())
            .await?
            .into_iter()
            .map(key_view)
            .collect())
    }

    /// Makes an API key for a user; the key is in the answer and nowhere else.
    pub async fn create_api_key(&self, user_id: i64, name: &str) -> Result<UserApiKeyCreated> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 200 {
            return Err(Error::invalid("an API key needs a name of at most 200 characters"));
        }
        self.user_row(user_id).await?;
        if api_key::Entity::find().filter(api_key::Column::UserId.eq(user_id)).all(self.conn()).await?.len()
            >= 50
        {
            return Err(Error::conflict("a user has at most 50 API keys"));
        }
        let secret = crypto::token(20)?;
        let row = api_key::ActiveModel {
            user_id: Set(user_id),
            name: Set(name.to_string()),
            prefix: Set(secret[..8].to_string()),
            key_hash: Set(crypto::digest(&secret)),
            created_at: Set(mediarr_db::now()),
            last_used_at: Set(None),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        Ok(UserApiKeyCreated { key: key_view(row), secret })
    }

    pub async fn delete_api_key(&self, user_id: i64, id: i64) -> Result<()> {
        let deleted = api_key::Entity::delete_many()
            .filter(api_key::Column::Id.eq(id))
            .filter(api_key::Column::UserId.eq(user_id))
            .exec(self.conn())
            .await?;
        if deleted.rows_affected == 0 {
            return Err(Error::not_found(format!("API key {id}")));
        }
        Ok(())
    }

    /// Ends every session and forgets checked Basic credentials of a user: after a password
    /// change, disabling, or removal.
    pub(crate) async fn forget(&self, user_id: i64, keep: Option<&str>) -> Result<()> {
        self.revoke_sessions(user_id, keep).await?;
        self.inner.basic.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, (id, _)| *id != user_id);
        Ok(())
    }
}

fn key_view(row: api_key::Model) -> UserApiKeyView {
    UserApiKeyView {
        id: row.id,
        name: row.name,
        prefix: row.prefix,
        created_at: row.created_at,
        last_used_at: row.last_used_at,
    }
}

/// A user about to be stored.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewUser {
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub avatar: Option<String>,
    pub user_type: UserType,
    pub password_hash: Option<String>,
    /// Plex id, user name and token.
    pub plex: Option<(String, String, String)>,
    /// Media server kind, user id and user name.
    pub media_server: Option<(String, String, String)>,
    pub permissions: i64,
    pub owner: bool,
    /// The permission set was already checked against who is creating the user, so it may be
    /// stored as it is, administrator included. Left false for accounts made by signing in,
    /// whose permissions come from a stored default and must never include administrator.
    pub permissions_checked: bool,
    /// Store exactly this user name and let the database refuse a clash, rather than pick the
    /// next free name. Set when someone types the name (creating a user by hand); left false
    /// when signing in, where two accounts of one name should become `name` and `name2`.
    pub exact_name: bool,
}

impl Users {
    /// A user name not taken yet: `name`, or `name` with a number after it.
    async fn free_username(&self, name: &str) -> Result<String> {
        let base: String = name.trim().chars().take(180).collect();
        let base = if base.is_empty() { "user".to_string() } else { base };
        let mut candidate = base.clone();
        for n in 2..1000 {
            let taken = user::Entity::find()
                .filter(user::Column::UsernameKey.eq(username_key(&candidate)))
                .one(self.conn())
                .await?;
            if taken.is_none() {
                return Ok(candidate);
            }
            candidate = format!("{base}{n}");
        }
        Err(Error::conflict(format!("no free user name like {base}")))
    }

    pub(crate) async fn insert_user(&self, new: NewUser) -> Result<user::Model> {
        // A typed-in name is stored exactly, and a clash is left to the unique index, so that
        // two requests for one name cannot both slip past a look-up and either create a second
        // account under a changed name or fail with a bare database error. A name that comes
        // from signing in keeps the old behaviour of picking the next free form.
        let username = if new.exact_name {
            let name = new.username.trim().to_string();
            check_username(&name)?;
            name
        } else {
            let name = self.free_username(&new.username).await?;
            check_username(&name)?;
            name
        };
        let email = new.email.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(str::to_string);
        if let Some(email) = &email {
            check_email(email)?;
        }
        // A name that comes from signing in or importing (a Plex friend, a media-server account)
        // may carry an address another account already holds. Two accounts must never share an
        // address, so it is left off the new account rather than kept and refused at every later
        // use. A typed-in account keeps its address; its creator is told when it is taken.
        let email = match &email {
            Some(value) if !new.exact_name && self.email_in_use(&username_key(value), None).await? => None,
            _ => email,
        };
        let now = mediarr_db::now();
        let preferences = serde_json::to_value(crate::model::UserPreferences::default()).unwrap_or_default();
        let plex_token = self.core().tokens().seal_optional(new.plex.as_ref().map(|p| p.2.as_str())).await?;
        let model = user::ActiveModel {
            username_key: Set(username_key(&username)),
            username: Set(username),
            email_key: Set(email.as_deref().map(username_key)),
            email: Set(email),
            display_name: Set(new.display_name),
            avatar: Set(new.avatar.map(|a| a.chars().take(1000).collect())),
            user_type: Set(new.user_type.as_str().into()),
            password_hash: Set(new.password_hash),
            plex_id: Set(new.plex.as_ref().map(|p| p.0.clone())),
            plex_username: Set(new.plex.as_ref().map(|p| p.1.clone())),
            plex_token: Set(plex_token),
            media_server_kind: Set(new.media_server.as_ref().map(|m| m.0.clone())),
            media_server_user_id: Set(new.media_server.as_ref().map(|m| m.1.clone())),
            media_server_username: Set(new.media_server.as_ref().map(|m| m.2.clone())),
            permissions: Set(if new.owner {
                permissions::ADMIN
            } else if new.permissions_checked {
                new.permissions
            } else {
                // Accounts made by signing in (Plex, Jellyfin, single sign-on) never start as
                // administrators, whatever a stored default permission set happens to hold.
                new.permissions & !permissions::ADMIN
            }),
            is_owner: Set(new.owner),
            disabled: Set(false),
            settings: Set(preferences),
            created_at: Set(now),
            updated_at: Set(now),
            last_login_at: Set(None),
            ..Default::default()
        };
        let row = match model.insert(self.conn()).await {
            Ok(row) => row,
            // The only unique index on the table besides the id is the one on the user name, so
            // a unique violation here means the name was taken between the look-up and now.
            Err(error) if new.exact_name && is_unique_violation(&error) => {
                return Err(Error::conflict(format!("the user name {} is taken", new.username.trim())));
            }
            Err(error) => return Err(error.into()),
        };
        self.core().events().publish(
            "user",
            mediarr_core::Action::Created,
            Some(row.id),
            &Self::view_with(&row, 0),
        );
        Ok(row)
    }

    /// Inserts the first owner under a lock, re-checking that no account exists yet, so two
    /// simultaneous first-run requests cannot each create an owner. Fails with a conflict when
    /// another account won the race; the caller may then sign in the ordinary way.
    pub(crate) async fn insert_first_owner(&self, mut new: NewUser) -> Result<user::Model> {
        let _first = FIRST_OWNER.lock().await;
        if self.user_count().await? > 0 {
            return Err(Error::conflict("the owner was already set up"));
        }
        new.owner = true;
        self.insert_user(new).await
    }
}

pub(crate) fn check_username(name: &str) -> Result<()> {
    let count = name.chars().count();
    if count == 0 || count > 200 || name.chars().any(char::is_control) {
        return Err(Error::invalid("a user name is 1 to 200 characters"));
    }
    Ok(())
}

pub(crate) fn check_email(email: &str) -> Result<()> {
    let valid = email.len() <= 320
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
        })
        && !email.chars().any(|c| c.is_whitespace() || c.is_control());
    if valid { Ok(()) } else { Err(Error::invalid(format!("{email} is not an email address"))) }
}

/// Whether a database error is a unique-index violation: PostgreSQL reports it as SQLSTATE
/// `23505`, SQLite as the constraint result code 19 in the low byte of its (possibly extended)
/// code.
fn is_unique_violation(error: &mediarr_db::sea_orm::DbErr) -> bool {
    match mediarr_db::engine_code(error) {
        Some(code) => code == "23505" || code.parse::<u32>().is_ok_and(|code| code & 0xff == 19),
        None => false,
    }
}
