//! The targets that sign in to an account at a service: Twitter (OAuth 1.0a, signed here) and
//! Trakt (the device code flow, with the application credentials the user enters).

use std::collections::BTreeMap;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use mediarr_core::announce::{Announcement, AnnouncementKind, Body, FileInfo, ItemInfo, TitleInfo};
use mediarr_http::Request;
use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field};
use crate::message::describe;
use crate::model::Renewal;
use crate::model::{COMMON, Ctx, Kind, Target};
use crate::net::{self, built};

type Problems = Vec<(String, String)>;

fn problem(list: &mut Problems, key: &str, message: &str) {
    list.push((key.to_string(), message.to_string()));
}

// ----- Twitter ------------------------------------------------------------------------------

pub const TWITTER: Kind = Kind {
    id: "Twitter",
    name: "Twitter",
    link: "https://twitter.com",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("consumerKey", "Consumer Key", "Consumer key from a Twitter application")
                .required(),
            Field::password(
                "consumerSecret",
                "Consumer Secret",
                "Consumer secret from a Twitter application",
            )
            .required(),
            Field::password("accessToken", "Access Token", "").required().advanced(),
            Field::password("accessTokenSecret", "Access Token Secret", "").required().advanced(),
            Field::text("mention", "Mention", "Mention this user in sent tweets"),
            Field::checkbox(
                "directMessage",
                "Direct Message",
                "Send a direct message instead of a public message",
                true,
            ),
            Field::oauth("authorizeNotification", "Connect to Twitter / X", "startOAuth"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if c.flag("directMessage") && c.text("mention").is_empty() {
            problem(&mut out, "mention", "must not be empty");
        }
        out
    },
    build: |settings| Ok(Box::new(Twitter(Cfg(settings.clone())))),
};

/// Percent-encoding as RFC 3986 has it, which OAuth signatures are made of.
fn pct(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn nonce() -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let mut hash = Sha1::new();
    hash.update(nanos.to_le_bytes());
    hash.update(COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_le_bytes());
    hash.update(std::process::id().to_le_bytes());
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The `Authorization` header of a request signed with HMAC-SHA1.
fn oauth_header(
    method: &str,
    url: &str,
    consumer: (&str, &str),
    token: Option<(&str, &str)>,
    extra_oauth: &[(&str, &str)],
    params: &[(&str, &str)],
    stamp: (i64, &str),
) -> Result<String> {
    let (timestamp, nonce) = stamp;
    let mut oauth: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), consumer.0.into()),
        ("oauth_nonce".into(), nonce.into()),
        ("oauth_signature_method".into(), "HMAC-SHA1".into()),
        ("oauth_timestamp".into(), timestamp.to_string()),
        ("oauth_version".into(), "1.0".into()),
    ];
    if let Some((token, _)) = token {
        oauth.push(("oauth_token".into(), token.into()));
    }
    oauth.extend(extra_oauth.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let mut signed: Vec<(String, String)> = oauth
        .iter()
        .cloned()
        .chain(params.iter().map(|(k, v)| (k.to_string(), v.to_string())))
        .map(|(k, v)| (pct(&k), pct(&v)))
        .collect();
    signed.sort();
    let normalized = signed.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let base = format!("{}&{}&{}", method.to_uppercase(), pct(url), pct(&normalized));
    let key = format!("{}&{}", pct(consumer.1), pct(token.map(|t| t.1).unwrap_or("")));
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(key.as_bytes())
        .map_err(|e| Error::Internal(e.to_string()))?;
    mac.update(base.as_bytes());
    oauth.push(("oauth_signature".into(), BASE64.encode(mac.finalize().into_bytes())));
    oauth.sort();
    let parts: Vec<String> = oauth.iter().map(|(k, v)| format!("{}=\"{}\"", pct(k), pct(v))).collect();
    Ok(format!("OAuth {}", parts.join(", ")))
}

struct Twitter(Cfg);

impl Twitter {
    async fn signed_post(
        &self,
        ctx: &Ctx,
        url: &str,
        token: Option<(&str, &str)>,
        extra_oauth: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> Result<net::Answer> {
        let c = &self.0;
        let now = mediarr_db::now().timestamp();
        let header = oauth_header(
            "POST",
            url,
            (c.str("consumerKey"), c.str("consumerSecret")),
            token,
            extra_oauth,
            form,
            (now, &nonce()),
        )?;
        let request = built(Request::post(url))?
            .header("Authorization", &header)
            .and_then(|r| r.form(form))
            .map_err(Error::from)?;
        net::send(ctx, "Twitter", request).await
    }

    async fn tweet(&self, ctx: &Ctx, text: &str) -> Result<()> {
        let c = &self.0;
        let token = Some((c.str("accessToken"), c.str("accessTokenSecret")));
        if c.flag("directMessage") {
            self.signed_post(
                ctx,
                "https://api.twitter.com/1.1/direct_messages/new.json",
                token,
                &[],
                &[("text", text), ("screen_name", c.str("mention"))],
            )
            .await?;
        } else {
            let status = if c.text("mention").is_empty() {
                text.to_string()
            } else {
                format!("{text} @{}", c.text("mention"))
            };
            self.signed_post(
                ctx,
                "https://api.twitter.com/1.1/statuses/update.json",
                token,
                &[],
                &[("status", &status)],
            )
            .await?;
        }
        Ok(())
    }
}

fn parse_form(body: &str) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(body.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

#[async_trait::async_trait]
impl Target for Twitter {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = describe(announcement, &ctx.usage_of(announcement), &ctx.app);
        let app = &ctx.app.name;
        let text = match &announcement.body {
            Body::Grab { .. } | Body::ReleaseGrab { .. } => format!("[{app}] Grabbed: {}", note.body),
            Body::Download { .. } | Body::ImportComplete { .. } => format!("[{app}] Imported: {}", note.body),
            Body::TitleAdded { title } => format!("[{app}] Added: {}", title.name),
            Body::FileDelete { .. } => format!("{}: {}", note.title, note.body),
            Body::TitleDelete { .. } => format!("{}: {}", note.title, note.body),
            Body::HealthIssue { .. } => format!("Health Issue: {}", note.body),
            Body::HealthRestored { issue } => format!("Health Issue Resolved: {}", issue.message),
            Body::ApplicationUpdate { .. } => format!("Application Updated: {}", note.body),
            Body::ManualInteractionRequired { .. } => format!("Manual Interaction Required: {}", note.body),
            Body::SubtitleDownload { .. } => format!("[{app}] Subtitles: {}", note.body),
            Body::ItemDelete { .. }
            | Body::Retag { .. }
            | Body::DownloadFailure { .. }
            | Body::ImportFailure { .. } => format!("{}: {}", note.title, note.body),
            Body::Maintenance { subject, .. } => format!("[{app}] {subject}"),
            Body::Request { notice } => format!("[{app}] {}", notice.subject),
            Body::Rename { .. } => return Ok(()),
        };
        self.tweet(ctx, &text).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.tweet(ctx, &format!("{}: Test Message @ {}", ctx.app.name, mediarr_db::now().to_rfc2822())).await
    }

    async fn action(&self, ctx: &Ctx, name: &str, query: &BTreeMap<String, String>) -> Result<Value> {
        let c = &self.0;
        if c.str("consumerKey").is_empty() || c.str("consumerSecret").is_empty() {
            return Err(Error::invalid("the consumer key and the consumer secret are needed first"));
        }
        match name {
            "startOAuth" => {
                let callback =
                    query.get("callbackUrl").filter(|u| !u.is_empty()).map(String::as_str).unwrap_or("oob");
                let answer = self
                    .signed_post(
                        ctx,
                        "https://api.twitter.com/oauth/request_token",
                        None,
                        &[("oauth_callback", callback)],
                        &[],
                    )
                    .await?;
                let found = parse_form(&answer.body);
                let token = found
                    .get("oauth_token")
                    .ok_or_else(|| Error::service("Twitter", "no request token was given"))?;
                Ok(json!({
                    "mode": "redirect",
                    "url": format!("https://api.twitter.com/oauth/authorize?oauth_token={}", pct(token)),
                    "next": "getOAuthToken",
                    "needsCode": true,
                    "params": { "oauth_token": token },
                }))
            }
            "getOAuthToken" => {
                let token = query
                    .get("oauth_token")
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| Error::invalid("oauth_token is needed"))?;
                let verifier = query
                    .get("oauth_verifier")
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| Error::invalid("oauth_verifier is needed"))?;
                let answer = self
                    .signed_post(
                        ctx,
                        "https://api.twitter.com/oauth/access_token",
                        Some((token, "")),
                        &[("oauth_verifier", verifier)],
                        &[],
                    )
                    .await?;
                let found = parse_form(&answer.body);
                let (Some(access), Some(secret)) =
                    (found.get("oauth_token"), found.get("oauth_token_secret"))
                else {
                    return Err(Error::service("Twitter", "no access token was given"));
                };
                Ok(
                    json!({ "pending": false, "fields": { "accessToken": access, "accessTokenSecret": secret } }),
                )
            }
            other => Err(Error::invalid(format!("there is no action named {other}"))),
        }
    }
}

// ----- Trakt --------------------------------------------------------------------------------

const TRAKT_API: &str = "https://api.trakt.tv";

pub const TRAKT: Kind = Kind {
    id: "Trakt",
    name: "Trakt",
    link: "https://trakt.tv/",
    message: None,
    supports: &[
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::ImportComplete,
    ],
    fields: |_| {
        vec![
            Field::text("clientId", "Client ID", "The client ID of your application at Trakt; sign in works with the application you register there")
                .required()
                .link("https://trakt.tv/oauth/applications"),
            Field::password("clientSecret", "Client Secret", "The client secret of your application at Trakt").required(),
            Field::password("accessToken", "Access Token", "").hidden(),
            Field::password("refreshToken", "Refresh Token", "").hidden(),
            Field::text("expires", "Expires", "").hidden(),
            Field::text("authUser", "Auth User", "").hidden(),
            Field::oauth("signIn", "Authenticate with Trakt", "startOAuth"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        for key in ["accessToken", "refreshToken", "expires"] {
            if c.str(key).is_empty() {
                problem(&mut out, "signIn", "Authenticate with Trakt first");
                break;
            }
        }
        out
    },
    build: |settings| {
        Ok(Box::new(Trakt { settings: Mutex::new(settings.clone()), renewal: Mutex::new(None) }))
    },
};

struct Trakt {
    settings: Mutex<Value>,
    renewal: Mutex<Option<Renewal>>,
}

impl Trakt {
    fn cfg(&self) -> Cfg {
        Cfg(self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn request(&self, request: Request, token: &str) -> Result<Request> {
        let c = self.cfg();
        let mut request = built(
            request
                .header("Accept", "application/json")
                .and_then(|r| r.header("trakt-api-version", "2"))
                .and_then(|r| r.header("trakt-api-key", c.str("clientId"))),
        )?;
        if !token.is_empty() {
            request = built(request.header("Authorization", &format!("Bearer {token}")))?;
        }
        Ok(request)
    }

    async fn refresh_if_needed(&self, ctx: &Ctx) -> Result<()> {
        let c = self.cfg();
        let expires = chrono::DateTime::parse_from_rfc3339(c.str("expires")).map(|d| d.to_utc()).ok();
        if expires.is_some_and(|e| e > mediarr_db::now() + chrono::Duration::minutes(5)) {
            return Ok(());
        }
        if c.str("refreshToken").is_empty() {
            return Err(Error::invalid("Trakt: authenticate with Trakt first"));
        }
        let body = json!({
            "refresh_token": c.str("refreshToken"),
            "client_id": c.str("clientId"),
            "client_secret": c.str("clientSecret"),
            "redirect_uri": "urn:ietf:wg:oauth:2.0:oob",
            "grant_type": "refresh_token",
        });
        let request =
            built(Request::post(&format!("{TRAKT_API}/oauth/token")))?.json(&body).map_err(Error::from)?;
        let answer = net::json(ctx, "Trakt", request).await?;
        let (Some(access), Some(expires_in)) =
            (answer["access_token"].as_str(), answer["expires_in"].as_i64())
        else {
            return Err(Error::service("Trakt", "the token could not be renewed"));
        };
        let expires = (mediarr_db::now() + chrono::Duration::seconds(expires_in)).to_rfc3339();
        let mut renewed = Map::new();
        renewed.insert("accessToken".into(), access.into());
        renewed.insert("expires".into(), expires.into());
        if let Some(refresh) = answer["refresh_token"].as_str() {
            renewed.insert("refreshToken".into(), refresh.into());
        }
        let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        for (key, value) in &renewed {
            settings[key.as_str()] = value.clone();
        }
        *self.renewal.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Renewal { spent: ("refreshToken", c.str("refreshToken").into()), settings: renewed });
        Ok(())
    }

    async fn collection(&self, ctx: &Ctx, remove: bool, items: Vec<Value>, list: &str) -> Result<()> {
        self.refresh_if_needed(ctx).await?;
        let path = if remove { "sync/collection/remove" } else { "sync/collection" };
        let request = self.request(
            built(Request::post(&format!("{TRAKT_API}/{path}")))?
                .json(&json!({ list: items }))
                .map_err(Error::from)?,
            self.cfg().str("accessToken"),
        )?;
        net::send(ctx, "Trakt", request).await.map(drop)
    }

    async fn user(&self, ctx: &Ctx, token: &str) -> Result<String> {
        let request = self.request(built(Request::get(&format!("{TRAKT_API}/users/settings")))?, token)?;
        let answer = net::json(ctx, "Trakt", request).await?;
        Ok(answer["user"]["ids"]["slug"].as_str().unwrap_or_default().to_string())
    }
}

/// Trakt's list of shows, in which an entry can name single episodes.
const TRAKT_SHOWS: &str = "shows";

/// A title as an entry of `list`.
fn trakt_title(title: &TitleInfo, list: &str) -> Value {
    let id = |source: &str| title.links.get(source).and_then(|t| t.parse::<i64>().ok());
    let mut ids = Map::new();
    if let Some(tmdb) = id("tmdb") {
        ids.insert("tmdb".into(), tmdb.into());
    }
    if let Some(tvdb) = id("tvdb").filter(|_| list == TRAKT_SHOWS) {
        ids.insert("tvdb".into(), tvdb.into());
    }
    ids.insert("imdb".into(), title.links.get("imdb").cloned().unwrap_or_default().into());
    json!({ "title": title.name, "year": title.year, "ids": ids })
}

/// The episodes `items` of a show, each with what `details` says of its file. Nothing when no
/// episode is known by its number: Trakt takes a show without episodes for all of them.
fn trakt_episodes(title: &TitleInfo, items: &[ItemInfo], details: &Map<String, Value>) -> Option<Value> {
    let mut seasons: BTreeMap<i32, Vec<Value>> = BTreeMap::new();
    for item in items {
        let (Some(season), Some(number)) = (item.parent_number, item.number) else { continue };
        let mut episode = details.clone();
        episode.insert("number".into(), number.into());
        seasons.entry(season).or_default().push(episode.into());
    }
    if seasons.is_empty() {
        tracing::debug!(show = %title.name, "Trakt is not told about a file without numbered episodes");
        return None;
    }
    let mut show = trakt_title(title, TRAKT_SHOWS);
    show["seasons"] = seasons
        .into_iter()
        .map(|(number, episodes)| json!({ "number": number, "episodes": episodes }))
        .collect();
    Some(show)
}

/// The resolution of the file's quality, as upstream sends it. The picture says it only for a
/// quality without one: a cropped film is lower than its class, and as wide or nearly.
fn trakt_resolution(file: &FileInfo) -> &'static str {
    let quality = file.quality.clone().unwrap_or_default().to_lowercase();
    let lines = [2160, 1080, 720, 576, 480]
        .into_iter()
        .find(|lines| quality.contains(&lines.to_string()))
        .unwrap_or_else(|| {
            let media = file.media_info.as_ref();
            let width = media.and_then(|m| m.width).unwrap_or(0);
            match media.and_then(|m| m.height).unwrap_or(0) {
                h if h >= 2000 || width >= 3200 => 2160,
                h if h >= 1000 || width >= 1800 => 1080,
                h if h >= 700 || width >= 1200 => 720,
                h if h >= 560 => 576,
                h if h > 0 => 480,
                _ => 0,
            }
        });
    match lines {
        2160 => "uhd_4k",
        1080 => "hd_1080p",
        720 => "hd_720p",
        576 => "sd_576p",
        480 => "sd_480p",
        _ => "",
    }
}

fn trakt_media(file: &FileInfo) -> &'static str {
    let quality = file.quality.clone().unwrap_or_default().to_lowercase();
    if quality.contains("bluray") || quality.contains("remux") {
        "bluray"
    } else if quality.contains("web") {
        "digital"
    } else if quality.contains("dvd") || quality.contains("hdtv") || quality.contains("tv") {
        "dvd"
    } else {
        ""
    }
}

fn trakt_audio(codec: &str) -> &'static str {
    match codec {
        "AC3" => "dolby_digital",
        "EAC3" => "dolby_digital_plus",
        "TrueHD" => "dolby_truehd",
        "EAC3 Atmos" => "dolby_digital_plus_atmos",
        "TrueHD Atmos" => "dolby_atmos",
        "DTS" | "DTS-ES" => "dts",
        "DTS-HD MA" => "dts_ma",
        "DTS-HD HRA" => "dts_hr",
        "DTS-X" => "dts_x",
        "MP3" => "mp3",
        "MP2" => "mp2",
        "Vorbis" => "ogg",
        "WMA" => "wma",
        "AAC" => "aac",
        "PCM" => "lpcm",
        "FLAC" => "flac",
        "Opus" => "ogg_opus",
        _ => "",
    }
}

fn trakt_hdr(range: &str) -> Option<&'static str> {
    let upper = range.to_uppercase();
    if upper.contains("HDR10+") || upper.contains("HDR10PLUS") {
        Some("hdr10_plus")
    } else if upper.contains("DV") || upper.contains("DOLBY") {
        Some("dolby_vision")
    } else if upper.contains("HLG") {
        Some("hlg")
    } else if upper.contains("HDR") {
        Some("hdr10")
    } else {
        None
    }
}

/// What a file is like, in Trakt's words.
fn trakt_details(file: &FileInfo) -> Map<String, Value> {
    let info = file.media_info.as_ref();
    let channels = info.and_then(|m| m.audio_channels).filter(|c| *c > 0.0);
    let mut details = Map::new();
    details.insert("resolution".into(), trakt_resolution(file).into());
    details.insert("media_type".into(), trakt_media(file).into());
    details.insert("audio_channels".into(), channels.map(|c| format!("{c:.1}")).unwrap_or_default().into());
    details.insert(
        "audio".into(),
        info.and_then(|m| m.audio_codec.as_deref()).map(trakt_audio).unwrap_or("").into(),
    );
    if let Some(hdr) = info.and_then(|m| m.video_dynamic_range.as_deref()).and_then(trakt_hdr) {
        details.insert("hdr".into(), hdr.into());
    }
    details
}

/// The entries of `list` that say `files` were collected: one for each file of a film, one
/// with all episodes for a show.
fn trakt_added(title: &TitleInfo, list: &str, items: &[ItemInfo], files: &[FileInfo]) -> Vec<Value> {
    let collected_at = Value::from(mediarr_db::now().to_rfc3339());
    let mut all = files.iter().map(|file| {
        let mut details = trakt_details(file);
        details.insert("collected_at".into(), collected_at.clone());
        details
    });
    if list != TRAKT_SHOWS {
        return all
            .map(|details| {
                let mut entry = trakt_title(title, list);
                for (name, value) in details {
                    entry[name] = value;
                }
                entry
            })
            .collect();
    }
    let Some(mut details) = all.next() else { return Vec::new() };
    // Which file holds which episode is not known here, so only what all files share is said.
    for other in all {
        details.retain(|name, value| other.get(name) == Some(value));
    }
    trakt_episodes(title, items, &details).into_iter().collect()
}

#[async_trait::async_trait]
impl Target for Trakt {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let Some(list) = ctx.usage_of(announcement).trakt_list else { return Ok(()) };
        let (remove, entries) = match &announcement.body {
            Body::Download { title, items, file, .. } => {
                (false, trakt_added(title, list, items, std::slice::from_ref(file)))
            }
            Body::ImportComplete { title, items, files, .. } => {
                (false, trakt_added(title, list, items, files))
            }
            Body::FileDelete { title, items, file, .. } => {
                // What another version still has a file of stays collected.
                let mut left = ctx.files.of_title(title.id).await?;
                left.retain(|other| other.id != file.id);
                if list == TRAKT_SHOWS {
                    let gone: Vec<ItemInfo> = items
                        .iter()
                        .filter(|item| !left.iter().any(|other| other.item_ids.contains(&item.id)))
                        .cloned()
                        .collect();
                    (true, trakt_episodes(title, &gone, &Map::new()).into_iter().collect())
                } else if left.is_empty() {
                    (true, vec![trakt_title(title, list)])
                } else {
                    return Ok(());
                }
            }
            Body::TitleDelete { title, .. } => (true, vec![trakt_title(title, list)]),
            _ => return Ok(()),
        };
        if entries.is_empty() {
            return Ok(());
        }
        self.collection(ctx, remove, entries, list).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.refresh_if_needed(ctx).await?;
        self.user(ctx, self.cfg().str("accessToken")).await.map(drop)
    }

    async fn action(&self, ctx: &Ctx, name: &str, query: &BTreeMap<String, String>) -> Result<Value> {
        let c = self.cfg();
        if c.str("clientId").is_empty() || c.str("clientSecret").is_empty() {
            return Err(Error::invalid(
                "the client ID and the client secret of your Trakt application are needed first",
            ));
        }
        match name {
            "startOAuth" => {
                let request = built(Request::post(&format!("{TRAKT_API}/oauth/device/code")))?
                    .json(&json!({ "client_id": c.str("clientId") }))
                    .map_err(Error::from)?;
                let answer = net::json(ctx, "Trakt", request).await?;
                let (Some(device), Some(user_code), Some(url)) = (
                    answer["device_code"].as_str(),
                    answer["user_code"].as_str(),
                    answer["verification_url"].as_str(),
                ) else {
                    return Err(Error::service("Trakt", "no device code was given"));
                };
                Ok(json!({
                    "mode": "device",
                    "url": url,
                    "userCode": user_code,
                    "interval": answer["interval"].as_i64().unwrap_or(5),
                    "expiresIn": answer["expires_in"].as_i64().unwrap_or(600),
                    "next": "getOAuthToken",
                    "params": { "deviceCode": device },
                }))
            }
            "getOAuthToken" => {
                let device = query
                    .get("deviceCode")
                    .filter(|d| !d.is_empty())
                    .ok_or_else(|| Error::invalid("deviceCode is needed"))?;
                let request = built(Request::post(&format!("{TRAKT_API}/oauth/device/token")))?
                    .json(&json!({ "code": device, "client_id": c.str("clientId"), "client_secret": c.str("clientSecret") }))
                    .map_err(Error::from)?;
                let answer = net::exchange(ctx, "Trakt", request).await?;
                match answer.status.as_u16() {
                    200 => {
                        let tokens = answer.json("Trakt")?;
                        let (Some(access), Some(refresh), Some(expires_in)) = (
                            tokens["access_token"].as_str(),
                            tokens["refresh_token"].as_str(),
                            tokens["expires_in"].as_i64(),
                        ) else {
                            return Err(Error::service("Trakt", "the tokens were not given"));
                        };
                        let user = self.user(ctx, access).await?;
                        Ok(json!({
                            "pending": false,
                            "fields": {
                                "accessToken": access,
                                "refreshToken": refresh,
                                "expires": (mediarr_db::now() + chrono::Duration::seconds(expires_in)).to_rfc3339(),
                                "authUser": user,
                            },
                        }))
                    }
                    400 | 429 => Ok(json!({ "pending": true })),
                    404 => Err(Error::invalid("Trakt: the device code is not valid")),
                    409 => Err(Error::invalid("Trakt: the code was already used")),
                    410 => Err(Error::invalid("Trakt: the code has expired; start again")),
                    418 => Err(Error::invalid("Trakt: the sign in was denied")),
                    _ => Err(net::failure("Trakt", answer.status, &answer.body)),
                }
            }
            other => Err(Error::invalid(format!("there is no action named {other}"))),
        }
    }

    fn renewal(&self) -> Option<Renewal> {
        self.renewal.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
