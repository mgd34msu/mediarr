//! Web Push: notices shown by the browsers users allowed to (upstream Seerr's `webpush` agent
//! and `UserPushSubscription`).
//!
//! A browser that allows notifications gives a subscription: the address of its push service
//! and two keys. A message to it is encrypted for that browser (RFC 8291, `aes128gcm`) and
//! signed with the installation's VAPID key (RFC 8292), which is made once and kept in the
//! settings. A subscription the push service no longer knows is forgotten.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use aws_lc_rs::{aead, agreement, error, hkdf, rand, signature};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use mediarr_core::announce::{Announcement, AnnouncementKind, Body, RecipientRole, RequestNotice};
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_http::Request;
use serde_json::{Value, json};

use crate::entity::push_subscription;
use crate::error::{Error, Result};
use crate::fields::{Cfg, Field};
use crate::model::{Ctx, Kind, Target};
use crate::net::{self, built};
use crate::request;

/// How long one push service is waited for. Well under what a whole delivery may take: a
/// browser whose service does not answer must not use up the time of the others.
const PUSH_TIME: Duration = Duration::from_secs(15);

/// The most push messages on their way at once.
const AT_ONCE: usize = 32;

/// The most a push message says, in bytes of JSON. A push service takes 4096 bytes, and the
/// encryption puts 103 of its own around the message.
const PAYLOAD: usize = 3900;

/// `text` cut so that it takes at most `room` bytes inside a JSON string.
fn fitting(text: &str, room: usize) -> String {
    let size = |c: char| match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    };
    if text.chars().map(size).sum::<usize>() <= room {
        return text.to_string();
    }
    let mut left = room.saturating_sub('…'.len_utf8());
    let mut out = String::new();
    for c in text.chars() {
        let Some(rest) = left.checked_sub(size(c)) else { break };
        left = rest;
        out.push(c);
    }
    out.push('…');
    out
}

/// The page a push message opens. While no address was set for the application, a whole one
/// would name this machine, which a phone cannot open: the path alone is opened by the service
/// worker on the site the browser subscribed at.
fn page(ctx: &Ctx, notice: &RequestNotice) -> String {
    if ctx.public_url().is_some() {
        return request::link(ctx, notice);
    }
    match notice.link.as_deref().unwrap_or("/requests").trim_start_matches('/') {
        "" => "./".to_string(),
        path => path.to_string(),
    }
}

/// The installation's VAPID keys, as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VapidSettings {
    /// The public key: an uncompressed P-256 point, base64url without padding.
    pub vapid_public: String,
    /// The private key, as a PKCS#8 document in base64.
    pub vapid_private: String,
}

impl Section for VapidSettings {
    const KEY: &'static str = "webPushKeys";
}

/// The keys Web Push messages are signed with.
pub struct Vapid {
    public: String,
    pair: signature::EcdsaKeyPair,
}

impl std::fmt::Debug for Vapid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vapid").field("public", &self.public).finish_non_exhaustive()
    }
}

fn crypto(what: &str) -> Error {
    Error::Internal(format!("web push: {what}"))
}

impl Vapid {
    /// The stored keys, or new ones, stored for next time.
    pub async fn load_or_make(settings: &SettingsStore) -> Result<Self> {
        let rng = rand::SystemRandom::new();
        let stored = settings.get::<VapidSettings>();
        if !stored.vapid_private.is_empty()
            && let Ok(pkcs8) = STANDARD.decode(&stored.vapid_private)
            && let Ok(pair) =
                signature::EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8)
        {
            let public = URL_SAFE_NO_PAD.encode(signature::KeyPair::public_key(&pair).as_ref());
            return Ok(Self { public, pair });
        }
        let pkcs8 =
            signature::EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                .map_err(|_| crypto("a key could not be made"))?;
        let pair =
            signature::EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref())
                .map_err(|_| crypto("the new key could not be read"))?;
        let public = URL_SAFE_NO_PAD.encode(signature::KeyPair::public_key(&pair).as_ref());
        settings
            .set(&VapidSettings {
                vapid_public: public.clone(),
                vapid_private: STANDARD.encode(pkcs8.as_ref()),
            })
            .await
            .map_err(|e| Error::Internal(e.to_string()))?;
        Ok(Self { public, pair })
    }

    /// The public key browsers subscribe with (upstream's `vapidPublic`).
    pub fn public_key(&self) -> &str {
        &self.public
    }

    /// The `Authorization` header for a push service at `endpoint`.
    fn authorization(&self, endpoint: &str, subject: &str) -> Result<String> {
        let url = url::Url::parse(endpoint).map_err(|_| Error::invalid("the push address is not a URL"))?;
        let audience = url.origin().ascii_serialization();
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let expires = mediarr_db::now().timestamp() + 12 * 3600;
        let claims = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&json!({ "aud": audience, "exp": expires, "sub": subject }))
                .unwrap_or_default(),
        );
        let unsigned = format!("{header}.{claims}");
        let signed = self
            .pair
            .sign(&rand::SystemRandom::new(), unsigned.as_bytes())
            .map_err(|_| crypto("the message could not be signed"))?;
        Ok(format!("vapid t={unsigned}.{}, k={}", URL_SAFE_NO_PAD.encode(signed.as_ref()), self.public))
    }
}

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand(prk: &hkdf::Prk, info: &[&[u8]], len: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; len];
    prk.expand(info, Len(len))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| crypto("a key could not be derived"))?;
    Ok(out)
}

fn decode_key(text: &str) -> Result<Vec<u8>> {
    let text = text.trim().trim_end_matches('=');
    URL_SAFE_NO_PAD
        .decode(text)
        .or_else(|_| STANDARD.decode(text))
        .map_err(|_| Error::invalid("a key of the subscription is not base64"))
}

/// `payload`, encrypted for a browser with its keys (RFC 8291).
pub fn encrypt(p256dh: &str, auth: &str, payload: &[u8]) -> Result<Vec<u8>> {
    let ua_public = decode_key(p256dh)?;
    let auth_secret = decode_key(auth)?;
    if ua_public.len() != 65 || auth_secret.len() != 16 {
        return Err(Error::invalid("the keys of the subscription have the wrong length"));
    }
    let rng = rand::SystemRandom::new();
    let as_private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| crypto("a key could not be made"))?;
    let as_public = as_private.compute_public_key().map_err(|_| crypto("a key could not be made"))?;
    let as_public = as_public.as_ref().to_vec();
    let ecdh = agreement::agree_ephemeral(
        as_private,
        agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &ua_public),
        error::Unspecified,
        |secret| Ok(secret.to_vec()),
    )
    .map_err(|_| Error::invalid("the browser's key is not a P-256 key"))?;
    let prk_key = hkdf::Salt::new(hkdf::HKDF_SHA256, &auth_secret).extract(&ecdh);
    let ikm = expand(&prk_key, &[b"WebPush: info\0", &ua_public, &as_public], 32)?;
    let mut salt = [0u8; 16];
    rand::SecureRandom::fill(&rng, &mut salt).map_err(|_| crypto("no randomness"))?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&ikm);
    let cek = expand(&prk, &[b"Content-Encoding: aes128gcm\0"], 16)?;
    let nonce = expand(&prk, &[b"Content-Encoding: nonce\0"], 12)?;
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| crypto("the key is wrong"))?,
    );
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| crypto("the nonce is wrong"))?;
    let mut record = payload.to_vec();
    record.push(2);
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .map_err(|_| crypto("the message could not be encrypted"))?;
    let mut body = Vec::with_capacity(16 + 4 + 1 + 65 + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(&as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

// ---- subscriptions ----

/// A browser that takes a user's push messages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushSubscriptionView {
    pub id: i64,
    pub user_id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    #[schema(required = true)]
    pub user_agent: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// What a browser gives when it subscribes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushSubscriptionInput {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    #[serde(default)]
    pub user_agent: Option<String>,
}

fn view(row: push_subscription::Model) -> PushSubscriptionView {
    PushSubscriptionView {
        id: row.id,
        user_id: row.user_id,
        endpoint: row.endpoint,
        p256dh: row.p256dh,
        auth: row.auth,
        user_agent: row.user_agent,
        created_at: row.created_at,
    }
}

/// A user's browsers.
pub async fn subscriptions(db: &mediarr_db::Db, user_id: i64) -> Result<Vec<PushSubscriptionView>> {
    Ok(push_subscription::Entity::find()
        .filter(push_subscription::Column::UserId.eq(user_id))
        .order_by_asc(push_subscription::Column::Id)
        .all(db.conn())
        .await?
        .into_iter()
        .map(view)
        .collect())
}

/// The most browsers kept for a user; the ones kept longest make way.
const BROWSERS: usize = 20;

/// Whether an address is one of the public internet.
fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                // Shared by providers and overlay networks, protocol use and benchmarking.
                || (a == 100 && (b & 0xc0) == 64)
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b & 0xfe) == 18))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            // An IPv4 address in IPv6 form, also through the translator of an IPv6 network.
            if v6.to_ipv4_mapped().is_some() || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = v6.octets();
                return public(IpAddr::V4(Ipv4Addr::new(a, b, c, d)));
            }
            // Global unicast, without the tunnels that carry another address and documentation.
            (s[0] & 0xe000) == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0x0db8))
        }
    }
}

fn not_public() -> Error {
    Error::Refused("the push address is on this machine or a private network, so it is not called".into())
}

/// A push address is whatever a signed-in user sends, and the push service of a browser is out
/// on the internet: one that names this machine or the home network is refused, so that nobody
/// makes the server call what is there. Without `ctx` only what the address itself says can be
/// judged; with it, what its name resolves to for the connection that is about to be made.
async fn check_endpoint(ctx: Option<&Ctx>, endpoint: &str) -> Result<()> {
    let url = url::Url::parse(endpoint).map_err(|_| Error::invalid("the push address is not a URL"))?;
    let refused = match url.host() {
        Some(url::Host::Ipv4(v4)) => !public(v4.into()),
        Some(url::Host::Ipv6(v6)) => !public(v6.into()),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            let mut refused = name == "localhost" || name.ends_with(".localhost");
            // A name that does not resolve here is reached only through a proxy, or not at all.
            if let Some(ctx) = ctx
                && !refused
                && let Ok(found) = ctx.http.policy().connect_addresses(name).await
            {
                refused = found.iter().any(|a| !public(a.ip()));
            }
            refused
        }
        None => return Err(Error::invalid("the push address is not a URL")),
    };
    if refused { Err(not_public()) } else { Ok(()) }
}

/// Keeps a browser for a user; one that was kept for someone else moves to this user.
pub async fn register(
    db: &mediarr_db::Db,
    user_id: i64,
    input: PushSubscriptionInput,
) -> Result<PushSubscriptionView> {
    let endpoint = input.endpoint.trim().to_string();
    if !endpoint.starts_with("https://") || endpoint.len() > 2000 {
        return Err(Error::invalid("the push address is an https address of at most 2000 characters"));
    }
    check_endpoint(None, &endpoint).await.map_err(|error| Error::invalid(error.to_string()))?;
    if decode_key(&input.p256dh)?.len() != 65 || decode_key(&input.auth)?.len() != 16 {
        return Err(Error::invalid("the keys of the subscription are not a browser's push keys"));
    }
    let user_agent = input.user_agent.map(|a| a.chars().take(500).collect::<String>());
    let existing = push_subscription::Entity::find()
        .filter(push_subscription::Column::Endpoint.eq(endpoint.clone()))
        .one(db.conn())
        .await?;
    let row = match existing {
        Some(row) => {
            let mut active: push_subscription::ActiveModel = row.into();
            active.user_id = Set(user_id);
            active.p256dh = Set(input.p256dh);
            active.auth = Set(input.auth);
            active.user_agent = Set(user_agent);
            active.update(db.conn()).await?
        }
        None => {
            push_subscription::ActiveModel {
                user_id: Set(user_id),
                endpoint: Set(endpoint),
                p256dh: Set(input.p256dh),
                auth: Set(input.auth),
                user_agent: Set(user_agent),
                created_at: Set(mediarr_db::now()),
                ..Default::default()
            }
            .insert(db.conn())
            .await?
        }
    };
    let kept = subscriptions(db, user_id).await?;
    let excess = kept.len().saturating_sub(BROWSERS);
    for old in kept.iter().filter(|s| s.id != row.id).take(excess) {
        push_subscription::Entity::delete_by_id(old.id).exec(db.conn()).await?;
    }
    Ok(view(row))
}

/// Forgets a user's browser.
pub async fn unregister(db: &mediarr_db::Db, user_id: i64, endpoint: &str) -> Result<()> {
    let deleted = push_subscription::Entity::delete_many()
        .filter(push_subscription::Column::UserId.eq(user_id))
        .filter(push_subscription::Column::Endpoint.eq(endpoint))
        .exec(db.conn())
        .await?;
    if deleted.rows_affected == 0 {
        return Err(Error::NotFound(format!("push subscription {endpoint}")));
    }
    Ok(())
}

/// Forgets every browser of a user, when the user is removed.
pub async fn forget_user(db: &mediarr_db::Db, user_id: i64) -> Result<()> {
    push_subscription::Entity::delete_many()
        .filter(push_subscription::Column::UserId.eq(user_id))
        .exec(db.conn())
        .await?;
    Ok(())
}

// ---- the target ----

pub const WEBPUSH: Kind = Kind {
    id: "WebPush",
    name: "Web Push",
    link: "https://developer.mozilla.org/docs/Web/API/Push_API",
    message: Some(
        "Web Push shows request and issue notices in the browsers of the users who allowed it in their profile. Browsers only allow it on an https address or on localhost.",
    ),
    supports: &[AnnouncementKind::Request],
    fields: |_| {
        vec![
            Field::text(
                "subject",
                "Contact",
                "How push services can reach whoever runs this installation: mailto:you@example.org or an https address; the application URL when left empty",
            ),
            crate::targets::services::request_poster_field(),
        ]
    },
    validate: |settings| {
        let subject = Cfg(settings.clone()).text("subject");
        if !subject.is_empty() && !(subject.starts_with("mailto:") || subject.starts_with("https://")) {
            return vec![("subject".into(), "starts with mailto: or https://".into())];
        }
        Vec::new()
    },
    build: |settings| Ok(Box::new(WebPush(Cfg(settings.clone())))),
};

struct WebPush(Cfg);

impl WebPush {
    fn subject(&self, ctx: &Ctx) -> String {
        let given = self.0.text("subject");
        if !given.is_empty() {
            return given;
        }
        let url = ctx.app_url();
        if url.starts_with("https://") { url } else { "mailto:admin@localhost".into() }
    }

    fn payload(&self, ctx: &Ctx, notice: &RequestNotice, admin: bool) -> Value {
        let mut payload = json!({
            "notificationType": notice.event.upstream_name(),
            "subject": crate::targets::cut_text(&notice.subject, 250),
            "message": "",
            "actionUrl": page(ctx, notice),
            "actionUrlTitle": format!("View in {}", ctx.app_title()),
            "requestId": notice.request.as_ref().map(|r| r.id),
            "issueId": notice.issue.as_ref().map(|i| i.id),
            "pendingRequestsCount": notice.pending_requests,
            "isAdmin": admin,
        });
        if self.0.flag("embedPoster")
            && let Some(image) = request::image(ctx, notice)
        {
            payload["image"] = image.into();
        }
        // The message takes what the rest leaves: issue texts run to thousands of characters.
        let room = PAYLOAD.saturating_sub(payload.to_string().len());
        payload["message"] = fitting(&notice.message, room).into();
        payload
    }

    async fn push_to(&self, ctx: &Ctx, subscription: &PushSubscriptionView, payload: &Value) -> Result<()> {
        check_endpoint(Some(ctx), &subscription.endpoint).await?;
        let body = encrypt(&subscription.p256dh, &subscription.auth, payload.to_string().as_bytes())?;
        let authorization = ctx.vapid.authorization(&subscription.endpoint, &self.subject(ctx))?;
        let request = built(
            Request::post(&subscription.endpoint)
                .and_then(|r| r.header("Authorization", &authorization))
                .and_then(|r| r.header("TTL", "86400"))
                .and_then(|r| r.header("Urgency", "normal"))
                .and_then(|r| r.header("Content-Encoding", "aes128gcm"))
                .and_then(|r| r.body("application/octet-stream", body)),
        )?
        // A push service takes the message where it was sent; one that points elsewhere
        // could point into the home network.
        .without_redirects()
        .timeout(PUSH_TIME);
        let answer = net::exchange(ctx, "the push service", request).await?;
        match answer.status.as_u16() {
            200..=299 => Ok(()),
            404 | 410 => {
                push_subscription::Entity::delete_by_id(subscription.id).exec(ctx.db.conn()).await?;
                tracing::info!(
                    user = subscription.user_id,
                    "a browser's push subscription expired and was forgotten"
                );
                Ok(())
            }
            _ => Err(net::failure("the push service", answer.status, &answer.body)),
        }
    }
}

#[async_trait::async_trait]
impl Target for WebPush {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let Body::Request { notice } = &announcement.body else { return Ok(()) };
        let mut by_user: BTreeMap<i64, bool> = BTreeMap::new();
        for recipient in notice.recipients.iter().filter(|r| r.wants("webpush")) {
            by_user.insert(recipient.user.id, recipient.role == RecipientRole::Manager);
        }
        let mut due = Vec::new();
        for (user, admin) in by_user {
            let payload = self.payload(ctx, notice, admin);
            for subscription in subscriptions(&ctx.db, user).await? {
                due.push((subscription, payload.clone()));
            }
        }
        let turns = tokio::sync::Semaphore::new(AT_ONCE);
        let sent = due.iter().map(|(subscription, payload)| {
            let turns = &turns;
            async move {
                // Never refused: nothing closes the semaphore.
                let _turn = turns.acquire().await;
                self.push_to(ctx, subscription, payload).await.inspect_err(|error| {
                    tracing::warn!(%error, user = subscription.user_id, "a push message could not be delivered");
                })
            }
        });
        let outcomes = futures_util::future::join_all(sent).await;
        outcomes.into_iter().find(Result::is_err).unwrap_or(Ok(()))
    }

    async fn test(&self, _ctx: &Ctx) -> Result<()> {
        Err(Error::invalid(
            "Web Push goes to the browsers of users: test it with the request notice test, which sends to your own browsers",
        ))
    }
}
