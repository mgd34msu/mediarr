//! The targets that belong to a media setup: Discord, Plex, Emby and Jellyfin (MediaBrowser),
//! Kodi (Xbmc), Subsonic and Synology's indexer.

use std::collections::BTreeMap;
use std::path::Path;

use md5::Digest as _;
use mediarr_core::announce::{Announcement, AnnouncementKind, Body, FileInfo, ReleaseInfo, TitleInfo};
use mediarr_fs::Program;
use mediarr_http::Request;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field, valid_host, valid_url_base};
use crate::message::{describe, headline, image, links, page, poster, size_text};
use crate::model::{ALL, Ctx, Kind, Target};
use crate::net::{self, built};
use crate::usage::{KodiLibrary, NotificationUse};

type Problems = Vec<(String, String)>;

fn problem(list: &mut Problems, key: &str, message: &str) {
    list.push((key.to_string(), message.to_string()));
}

fn url_encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

// ----- Discord ------------------------------------------------------------------------------

const DISCORD_FIELDS: &[(&str, &str)] = &[
    ("overview", "Overview"),
    ("rating", "Rating"),
    ("genres", "Genres"),
    ("quality", "Quality"),
    ("codecs", "Codecs"),
    ("group", "Group"),
    ("size", "Size"),
    ("languages", "Languages"),
    ("subtitles", "Subtitles"),
    ("links", "Links"),
    ("release", "Release"),
    ("poster", "Poster"),
    ("fanart", "Fanart"),
    ("indexer", "Indexer"),
    ("customFormats", "Custom Formats"),
    ("customFormatScore", "Custom Format Score"),
    ("tags", "Tags"),
    ("downloadTitle", "Download Title"),
];

const GRAB_DEFAULT: &[&str] =
    &["overview", "rating", "genres", "quality", "group", "size", "links", "release", "poster", "fanart"];
const IMPORT_DEFAULT: &[&str] = &[
    "overview",
    "rating",
    "genres",
    "quality",
    "codecs",
    "group",
    "size",
    "languages",
    "subtitles",
    "links",
    "release",
    "poster",
    "fanart",
];
const MANUAL_DEFAULT: &[&str] =
    &["overview", "rating", "genres", "quality", "group", "size", "links", "poster", "fanart"];

const COLOR_DANGER: i64 = 15749200;
const COLOR_SUCCESS: i64 = 2605644;
const COLOR_WARNING: i64 = 16753920;
const COLOR_STANDARD: i64 = 16761392;
const COLOR_UPGRADE: i64 = 4089856;

pub const DISCORD: Kind = Kind {
    id: "Discord",
    name: "Discord",
    link: "https://discord.com/",
    message: None,
    supports: ALL,
    fields: |_| {
        vec![
            Field::url("webHookUrl", "Webhook URL", "Discord channel webhook url").required().secret(),
            Field::text(
                "username",
                "Username",
                "The username posting as, defaults to Discord webhook default",
            ),
            Field::url(
                "avatar",
                "Avatar",
                "Change the avatar that is used for messages from this integration",
            ),
            Field::text("author", "Author", "Overrides the embed author with this name").advanced(),
            Field::multi_select(
                "grabFields",
                "On Grab Fields",
                "Change the fields that are passed in for this 'on grab' notification",
                DISCORD_FIELDS,
                GRAB_DEFAULT,
            ),
            Field::multi_select(
                "importFields",
                "On Import Fields",
                "Change the fields that are passed in for this 'on import' notification",
                DISCORD_FIELDS,
                IMPORT_DEFAULT,
            ),
            Field::multi_select(
                "manualInteractionFields",
                "On Manual Interaction Fields",
                "Change the fields that are passed in for this 'on manual interaction' notification",
                DISCORD_FIELDS,
                MANUAL_DEFAULT,
            ),
            Field::checkbox(
                "enableMentions",
                "Enable Mentions",
                "Mention the users who want request and issue notices on Discord, by the Discord ids in their profile",
                true,
            ),
            Field::text(
                "webhookRoleId",
                "Notification Role ID",
                "The id of a role to mention in notices for those who approve requests and handle issues",
            ),
            Field::text("threadId", "Thread ID", "Post into this thread of a forum channel").advanced(),
            crate::targets::services::request_poster_field(),
            Field::select(
                "embedColor",
                "Request Embed Color",
                "The colour of request and issue notices; by event, or one colour for all",
                &[("AUTO", "By event")]
                    .into_iter()
                    .chain(crate::request::color_options())
                    .collect::<Vec<_>>(),
                "AUTO",
            )
            .advanced(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let role = c.text("webhookRoleId");
        if !role.is_empty() && !crate::request::is_snowflake(&role) {
            return vec![("webhookRoleId".into(), "is a Discord id: 17 to 20 digits".into())];
        }
        Vec::new()
    },
    build: |settings| Ok(Box::new(Discord(Cfg(settings.clone())))),
};

struct Discord(Cfg);

fn inline_field(name: &str, value: impl Into<String>, inline: bool) -> Value {
    json!({ "name": name, "value": value.into(), "inline": inline })
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}...", text.chars().take(max).collect::<String>().trim_end())
    }
}

struct Detail<'a> {
    title: &'a TitleInfo,
    release: Option<&'a ReleaseInfo>,
    file: Option<&'a FileInfo>,
}

fn discord_fields(
    ctx: &Ctx,
    usage: &NotificationUse,
    chosen: &[String],
    d: &Detail<'_>,
) -> (Vec<Value>, Option<String>, Option<String>) {
    let _ = ctx;
    let mut fields = Vec::new();
    let (mut thumb, mut art) = (None, None);
    let has = |key: &str| chosen.iter().any(|c| c == key);
    for (key, _) in DISCORD_FIELDS {
        if !has(key) {
            continue;
        }
        match *key {
            "overview" => {
                if let Some(text) = d.title.overview.as_deref().filter(|t| !t.is_empty()) {
                    fields.push(inline_field("Overview", cut(text, 300), false));
                }
            }
            "rating" => {
                if let Some(rating) = d.title.ratings.values().next() {
                    fields.push(inline_field("Rating", format!("{rating:.1}"), true));
                }
            }
            "genres" => {
                if !d.title.genres.is_empty() {
                    fields.push(inline_field(
                        "Genres",
                        d.title.genres.iter().take(5).cloned().collect::<Vec<_>>().join(", "),
                        true,
                    ));
                }
            }
            "quality" => {
                let quality = d
                    .file
                    .and_then(|f| f.quality.clone())
                    .or_else(|| d.release.and_then(|r| r.quality.clone()));
                if let Some(quality) = quality {
                    fields.push(inline_field("Quality", quality, true));
                }
            }
            "codecs" => {
                if let Some(info) = d.file.and_then(|f| f.media_info.as_ref()) {
                    let video = info.video_codec.clone().unwrap_or_default();
                    let audio = info.audio_codec.clone().unwrap_or_default();
                    let text = [video, audio]
                        .iter()
                        .filter(|t| !t.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" / ");
                    if !text.is_empty() {
                        fields.push(inline_field("Codecs", text, true));
                    }
                }
            }
            "group" => {
                let group = d
                    .file
                    .and_then(|f| f.release_group.clone())
                    .or_else(|| d.release.and_then(|r| r.release_group.clone()));
                if let Some(group) = group.filter(|g| !g.is_empty()) {
                    fields.push(inline_field("Group", group, true));
                }
            }
            "size" => {
                let size = d.file.map(|f| f.size).or_else(|| d.release.and_then(|r| r.size));
                if let Some(size) = size {
                    fields.push(inline_field("Size", size_text(size), true));
                }
            }
            "languages" => {
                let languages = d
                    .file
                    .map(|f| f.languages.clone())
                    .or_else(|| d.release.map(|r| r.languages.clone()))
                    .unwrap_or_default();
                if !languages.is_empty() {
                    fields.push(inline_field("Languages", languages.join(", "), true));
                }
            }
            "subtitles" => {
                if let Some(info) =
                    d.file.and_then(|f| f.media_info.as_ref()).filter(|i| !i.subtitles.is_empty())
                {
                    fields.push(inline_field("Subtitles", info.subtitles.join(", "), true));
                }
            }
            "links" => {
                let all: Vec<String> = usage.links.iter().map(|l| l.id.to_string()).collect();
                let text = links(d.title, usage, &all)
                    .into_iter()
                    .map(|(label, url)| format!("[{label}]({url})"))
                    .collect::<Vec<_>>()
                    .join(" / ");
                if !text.is_empty() {
                    fields.push(inline_field("Links", text, false));
                }
            }
            "release" => {
                if let Some(release) = d.release {
                    fields.push(inline_field("Release", cut(&release.title, 1000), false));
                }
            }
            "poster" => thumb = poster(d.title).map(str::to_string),
            "fanart" => art = image(d.title, "fanart").map(str::to_string),
            "indexer" => {
                if let Some(indexer) = d.release.and_then(|r| r.indexer.clone()) {
                    fields.push(inline_field("Indexer", indexer, true));
                }
            }
            "customFormats" => {
                let formats = d
                    .file
                    .map(|f| f.custom_formats.clone())
                    .or_else(|| d.release.map(|r| r.custom_formats.clone()))
                    .unwrap_or_default();
                if !formats.is_empty() {
                    fields.push(inline_field("Custom Formats", formats.join(", "), false));
                }
            }
            "customFormatScore" => {
                let score = d
                    .file
                    .map(|f| f.custom_format_score)
                    .or_else(|| d.release.map(|r| r.custom_format_score));
                if let Some(score) = score {
                    fields.push(inline_field("Custom Format Score", score.to_string(), true));
                }
            }
            "tags" => {
                if !d.title.tags.is_empty() {
                    fields.push(inline_field("Tags", d.title.tags.join(", "), true));
                }
            }
            "downloadTitle" => {
                if let Some(release) = d.release {
                    fields.push(inline_field("Download", cut(&release.title, 1000), false));
                }
            }
            _ => {}
        }
    }
    (fields, thumb, art)
}

impl Discord {
    /// Where messages go: the webhook, in the thread that is set.
    fn address(&self) -> String {
        let mut url = self.0.text("webHookUrl");
        let thread = self.0.text("threadId");
        if !thread.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&format!("thread_id={}", url_encoded(&thread)));
        }
        url
    }

    async fn post(&self, ctx: &Ctx, mut embed: Value) -> Result<()> {
        let c = &self.0;
        // Discord refuses the message over a longer title or description; a season pack with
        // many refused files says a lot.
        for (key, max) in [("title", 256), ("description", 4096)] {
            if let Some(text) = embed[key].as_str() {
                embed[key] = crate::targets::cut_text(text, max).into();
            }
        }
        let mut payload = json!({ "embeds": [embed] });
        if !c.text("username").is_empty() {
            payload["username"] = c.text("username").into();
        }
        if !c.text("avatar").is_empty() {
            payload["avatar_url"] = c.text("avatar").into();
        }
        let request = built(Request::post(&self.address()))?.json(&payload).map_err(Error::from)?;
        net::send(ctx, "Discord", request).await.map(drop)
    }

    fn embed(&self, ctx: &Ctx, title: &str, description: Option<String>, color: i64) -> Value {
        let c = &self.0;
        let name = if c.text("author").is_empty() {
            if c.text("username").is_empty() { ctx.app.name.clone() } else { c.text("username") }
        } else {
            c.text("author")
        };
        let mut author = json!({ "name": name });
        if !c.text("avatar").is_empty() {
            author["icon_url"] = c.text("avatar").into();
        }
        let mut embed = json!({ "author": author, "title": title, "color": color, "timestamp": mediarr_db::now().to_rfc3339() });
        if let Some(text) = description {
            embed["description"] = text.into();
        }
        embed
    }
}

#[async_trait::async_trait]
impl Target for Discord {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let mediarr_core::announce::Body::Request { notice } = &announcement.body {
            let payload = crate::request::discord_payload(ctx, &self.0, notice);
            let request = built(Request::post(&self.address()))?.json(&payload).map_err(Error::from)?;
            return net::send(ctx, "Discord", request).await.map(drop);
        }
        let usage = ctx.usage_of(announcement);
        let note = describe(announcement, &usage, &ctx.app);
        let mut embed = self.embed(ctx, &note.title, None, COLOR_STANDARD);
        let fill = |embed: &mut Value, key: &str, detail: &Detail<'_>| {
            let (fields, thumb, art) = discord_fields(ctx, &usage, &self.0.list(key), detail);
            if !fields.is_empty() {
                embed["fields"] = fields.into();
            }
            if let Some(url) = thumb {
                embed["thumbnail"] = json!({ "url": url });
            }
            if let Some(url) = art {
                embed["image"] = json!({ "url": url });
            }
            if let Some(url) = page(detail.title, &usage) {
                embed["url"] = url.into();
            }
        };
        match &announcement.body {
            Body::Grab { title, release, .. } => {
                embed["description"] = headline(title).into();
                embed["color"] = COLOR_STANDARD.into();
                fill(&mut embed, "grabFields", &Detail { title, release: Some(release), file: None });
            }
            Body::ReleaseGrab { release } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_STANDARD.into();
                let mut fields = Vec::new();
                if let Some(indexer) = &release.indexer {
                    fields.push(json!({ "name": "Indexer", "value": indexer, "inline": true }));
                }
                if let Some(size) = release.size {
                    fields.push(
                        json!({ "name": "Size", "value": crate::message::size_text(size), "inline": true }),
                    );
                }
                if let Some(client) = &release.download_client {
                    fields.push(json!({ "name": "Download client", "value": client, "inline": true }));
                }
                if !fields.is_empty() {
                    embed["fields"] = fields.into();
                }
            }
            Body::Download { title, file, release, is_upgrade, .. } => {
                embed["description"] = headline(title).into();
                embed["color"] = (if *is_upgrade { COLOR_UPGRADE } else { COLOR_SUCCESS }).into();
                fill(
                    &mut embed,
                    "importFields",
                    &Detail { title, release: release.as_ref(), file: Some(file) },
                );
            }
            Body::ImportComplete { title, files, release, .. } => {
                embed["description"] = headline(title).into();
                embed["color"] = COLOR_SUCCESS.into();
                fill(
                    &mut embed,
                    "importFields",
                    &Detail { title, release: release.as_ref(), file: files.first() },
                );
            }
            Body::ManualInteractionRequired { title, release, messages } => {
                embed["description"] = format!(
                    "{}\n{}",
                    title.as_ref().map(headline).unwrap_or_else(|| release.title.clone()),
                    messages.join("\n")
                )
                .into();
                embed["color"] = COLOR_WARNING.into();
                if let Some(title) = title {
                    fill(
                        &mut embed,
                        "manualInteractionFields",
                        &Detail { title, release: Some(release), file: None },
                    );
                }
            }
            Body::Rename { title, files } => {
                embed["description"] = format!("{}\n{} file(s) renamed", headline(title), files.len()).into();
                if let Some(url) = page(title, &usage) {
                    embed["url"] = url.into();
                }
                if let Some(url) = poster(title) {
                    embed["thumbnail"] = json!({ "url": url });
                }
            }
            Body::TitleAdded { title } => {
                embed["description"] = format!("{} added to library", headline(title)).into();
                embed["color"] = COLOR_SUCCESS.into();
                if let Some(url) = page(title, &usage) {
                    embed["url"] = url.into();
                }
                if let Some(url) = poster(title) {
                    embed["thumbnail"] = json!({ "url": url });
                }
            }
            Body::TitleDelete { title, .. } | Body::FileDelete { title, .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_DANGER.into();
                if let Some(url) = poster(title) {
                    embed["thumbnail"] = json!({ "url": url });
                }
            }
            Body::HealthIssue { issue } => {
                embed["description"] = issue.message.clone().into();
                embed["color"] = (if issue.level == "error" { COLOR_DANGER } else { COLOR_WARNING }).into();
            }
            Body::HealthRestored { .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_SUCCESS.into();
            }
            Body::ApplicationUpdate { .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_SUCCESS.into();
            }
            Body::Maintenance { .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_WARNING.into();
            }
            // Sent as its own message, before this point.
            Body::Request { notice } => {
                embed["description"] = notice.message.clone().into();
                embed["color"] = crate::request::EmbedColor::of(notice.event).value().into();
            }
            Body::SubtitleDownload { title, .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_SUCCESS.into();
                if let Some(url) = page(title, &usage) {
                    embed["url"] = url.into();
                }
                if let Some(url) = poster(title) {
                    embed["thumbnail"] = json!({ "url": url });
                }
            }
            Body::ItemDelete { title, .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_DANGER.into();
                if let Some(url) = poster(title) {
                    embed["thumbnail"] = json!({ "url": url });
                }
            }
            Body::Retag { title, .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_STANDARD.into();
                if let Some(url) = page(title, &usage) {
                    embed["url"] = url.into();
                }
            }
            Body::DownloadFailure { .. } | Body::ImportFailure { .. } => {
                embed["description"] = note.body.clone().into();
                embed["color"] = COLOR_DANGER.into();
            }
        }
        self.post(ctx, embed).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let embed = self.embed(
            ctx,
            "Test Notification",
            Some(format!("This is a test message from {}", ctx.app.name)),
            COLOR_SUCCESS,
        );
        self.post(ctx, embed).await
    }
}

// ----- Plex ---------------------------------------------------------------------------------

const PLEX_TV: &str = "https://plex.tv";

pub const PLEX: Kind = Kind {
    id: "PlexServer",
    name: "Plex Media Server",
    link: "https://www.plex.tv/",
    message: None,
    supports: &[
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::ImportComplete,
    ],
    fields: |_| {
        vec![
            Field::select(
                "server",
                "Plex Media Server",
                "Choose a server of your plex.tv account to fill in the connection",
                &[],
                "",
            )
            .options_from("getServers"),
            Field::text("host", "Host", "The hostname or IP address of your Plex Media Server").required(),
            Field::number("port", "Port", "", 1..=65535, 32400),
            Field::checkbox(
                "useSsl",
                "Use SSL",
                "Connect to Plex Media Server over HTTPS instead of HTTP",
                false,
            ),
            Field::text(
                "urlBase",
                "URL Base",
                "Adds a prefix to the Plex Media Server url, such as http://[host]:[port]/[urlBase]",
            )
            .advanced(),
            Field::password("authToken", "Auth Token", "").hidden(),
            Field::checkbox(
                "updateLibrary",
                "Update Library",
                "Update the library on Import & Rename?",
                true,
            ),
            Field::text(
                "mapFrom",
                "Map Paths From",
                "Radarr path, used to alter how Radarr sees the path vs how Plex sees it",
            )
            .advanced(),
            Field::text(
                "mapTo",
                "Map Paths To",
                "Plex path, used to alter how Plex sees the path vs how Radarr sees it",
            )
            .advanced(),
            Field::oauth("signIn", "Authenticate with Plex.tv", "startOAuth"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if !valid_host(c.str("host")) {
            problem(&mut out, "host", "must be a host name without a path");
        }
        if !valid_url_base(c.str("urlBase")) {
            problem(&mut out, "urlBase", "must start with / and not end with one");
        }
        out
    },
    build: |settings| Ok(Box::new(Plex(Cfg(settings.clone())))),
};

struct Plex(Cfg);

fn plex_identifier(ctx: &Ctx) -> String {
    use sha1::{Digest, Sha1};
    let mut hash = Sha1::new();
    hash.update(ctx.app.name.as_bytes());
    hash.update(ctx.app.application_url.as_bytes());
    let digest: String = hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("mediarr-{digest}")
}

fn plex_headers(request: Request, ctx: &Ctx, token: &str) -> Result<Request> {
    let mut request = built(
        request
            .header("Accept", "application/json")
            .and_then(|r| r.header("X-Plex-Client-Identifier", &plex_identifier(ctx)))
            .and_then(|r| r.header("X-Plex-Product", &ctx.app.name))
            .and_then(|r| r.header("X-Plex-Version", &ctx.app.version))
            .and_then(|r| r.header("X-Plex-Device-Name", &ctx.app.name)),
    )?;
    if !token.is_empty() {
        request = built(request.header("X-Plex-Token", token))?;
    }
    Ok(request)
}

/// The ways one connection of a server can be filled in. A secure one goes by the name in its
/// address at plex.tv, which the server's certificate is issued for; its bare IP address is
/// offered without SSL, for a network that does not resolve that name.
fn plex_choices(name: &str, connection: &Value) -> Vec<Value> {
    let (Some(address), Some(port), Some(protocol)) =
        (connection["address"].as_str(), connection["port"].as_i64(), connection["protocol"].as_str())
    else {
        return Vec::new();
    };
    let choice = |host: &str, secure: bool| {
        let scheme = if secure { "https" } else { "http" };
        let marked = if secure { ", SSL" } else { "" };
        json!({
            "value": format!("{scheme}://{host}:{port}"),
            "label": format!("{name} ({host}:{port}{marked})"),
            "fields": { "host": host, "port": port, "useSsl": secure },
        })
    };
    if protocol != "https" {
        return vec![choice(address, false)];
    }
    let named = connection["uri"]
        .as_str()
        .and_then(|uri| url::Url::parse(uri).ok())
        .and_then(|uri| uri.host_str().map(str::to_string));
    vec![choice(named.as_deref().unwrap_or(address), true), choice(address, false)]
}

/// What follows `folder` in `path`, when `path` is that folder or lies in it: `/data/tv-anime`
/// only begins like `/data/tv`.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder.trim_end_matches(['/', '\\']))?;
    (rest.is_empty() || rest.starts_with(['/', '\\'])).then_some(rest)
}

/// `path` with the folder `from` replaced by `to`, when it is in it.
fn mapped(path: &str, from: &str, to: &str) -> String {
    if from.is_empty() || to.is_empty() {
        return path.to_string();
    }
    match below(path, from) {
        Some(rest) => {
            let rest = if to.contains('\\') && !to.contains('/') {
                rest.replace('/', "\\")
            } else {
                rest.replace('\\', "/")
            };
            format!("{}{rest}", to.trim_end_matches(['/', '\\']))
        }
        None => path.to_string(),
    }
}

impl Plex {
    fn base(&self) -> String {
        let c = &self.0;
        net::base_url(c.flag("useSsl"), c.str("host"), c.int("port"), c.str("urlBase"))
    }

    async fn get(&self, ctx: &Ctx, path: &str, query: &[(&str, String)]) -> Result<net::Answer> {
        let request = plex_headers(
            built(Request::get(&format!("{}{path}", self.base())))?.query(query),
            ctx,
            self.0.str("authToken"),
        )?;
        net::send(ctx, "Plex Media Server", request).await
    }

    async fn sections(&self, ctx: &Ctx) -> Result<Vec<Value>> {
        let answer = self.get(ctx, "/library/sections", &[]).await?.json("Plex Media Server")?;
        Ok(answer["MediaContainer"]["Directory"].as_array().cloned().unwrap_or_default())
    }

    async fn refresh(&self, ctx: &Ctx, usage: &NotificationUse, title: &TitleInfo) -> Result<()> {
        let c = &self.0;
        if !c.flag("updateLibrary") {
            return Ok(());
        }
        let Some(raw) = title.path.as_deref().filter(|p| !p.is_empty()) else { return Ok(()) };
        let path = mapped(raw, c.str("mapFrom"), c.str("mapTo"));
        let folder = Path::new(raw).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let mut done = false;
        let sections = self.sections(ctx).await?;
        for section in sections.iter().filter(|s| s["type"].as_str() == Some(usage.plex_section)) {
            let Some(key) = section["key"].as_str() else { continue };
            let locations: Vec<&str> = section["Location"]
                .as_array()
                .map(|l| l.iter().filter_map(|l| l["path"].as_str()).collect())
                .unwrap_or_default();
            if locations.iter().any(|location| below(&path, location).is_some()) {
                let query = [("path", path.clone())];
                self.get(ctx, &format!("/library/sections/{key}/refresh"), &query).await?;
                done = true;
            }
        }
        if !done {
            // The path was not found under a library: look the folder up in each location.
            for section in sections.iter().filter(|s| s["type"].as_str() == Some(usage.plex_section)) {
                let Some(key) = section["key"].as_str() else { continue };
                for location in
                    section["Location"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str())
                {
                    let target = format!("{}/{folder}", location.trim_end_matches(['/', '\\']));
                    self.get(ctx, &format!("/library/sections/{key}/refresh"), &[("path", target)]).await?;
                }
            }
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl Target for Plex {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let usage = ctx.usage_of(announcement);
        match &announcement.body {
            Body::Download { title, .. }
            | Body::ImportComplete { title, .. }
            | Body::Rename { title, .. }
            | Body::FileDelete { title, .. } => self.refresh(ctx, &usage, title).await,
            Body::TitleDelete { title, deleted_files, .. } if *deleted_files => {
                self.refresh(ctx, &usage, title).await
            }
            _ => Ok(()),
        }
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        if self.0.str("authToken").is_empty() {
            return Err(Error::Authentication {
                service: "Plex Media Server".into(),
                message: "sign in with Plex.tv first".into(),
            });
        }
        self.sections(ctx).await.map(drop)
    }

    async fn action(&self, ctx: &Ctx, name: &str, query: &BTreeMap<String, String>) -> Result<Value> {
        match name {
            "startOAuth" => {
                let request = plex_headers(
                    built(Request::post(&format!("{PLEX_TV}/api/v2/pins")))?.query(&[("strong", "true")]),
                    ctx,
                    "",
                )?;
                let pin = net::json(ctx, "Plex.tv", request).await?;
                let (Some(id), Some(code)) = (pin["id"].as_i64(), pin["code"].as_str()) else {
                    return Err(Error::service("Plex.tv", "no sign in code was given"));
                };
                let url = format!(
                    "https://app.plex.tv/auth#?clientID={}&code={}&context%5Bdevice%5D%5Bproduct%5D={}",
                    url_encoded(&plex_identifier(ctx)),
                    url_encoded(code),
                    url_encoded(&ctx.app.name)
                );
                Ok(
                    json!({ "mode": "poll", "url": url, "interval": 2, "expiresIn": 600, "next": "getOAuthToken", "params": { "pinId": id.to_string(), "code": code } }),
                )
            }
            "getOAuthToken" => {
                let id = query
                    .get("pinId")
                    .filter(|i| !i.is_empty())
                    .ok_or_else(|| Error::invalid("pinId is needed"))?;
                let code = query.get("code").cloned().unwrap_or_default();
                let request = plex_headers(
                    built(Request::get(&format!("{PLEX_TV}/api/v2/pins/{}", url_encoded(id))))?
                        .query(&[("code", code)]),
                    ctx,
                    "",
                )?;
                let pin = net::json(ctx, "Plex.tv", request).await?;
                match pin["authToken"].as_str().filter(|t| !t.is_empty()) {
                    Some(token) => Ok(json!({ "pending": false, "fields": { "authToken": token } })),
                    None => Ok(json!({ "pending": true })),
                }
            }
            "getServers" => {
                let token = query
                    .get("authToken")
                    .cloned()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| self.0.str("authToken").to_string());
                if token.is_empty() {
                    return Ok(json!({ "options": [] }));
                }
                let request = plex_headers(
                    built(Request::get(&format!("{PLEX_TV}/api/v2/resources")))?
                        .query(&[("includeHttps", "1"), ("includeRelay", "0")]),
                    ctx,
                    &token,
                )?;
                let resources = net::json(ctx, "Plex.tv", request).await?;
                let mut options = Vec::new();
                for resource in resources
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["provides"].as_str().is_some_and(|p| p.contains("server")))
                {
                    let Some(name) = resource["name"].as_str() else { continue };
                    for connection in resource["connections"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|c| !c["relay"].as_bool().unwrap_or(false))
                    {
                        options.extend(plex_choices(name, connection));
                    }
                }
                Ok(json!({ "options": options }))
            }
            other => Err(Error::invalid(format!("there is no action named {other}"))),
        }
    }
}

// ----- Emby and Jellyfin --------------------------------------------------------------------

pub const MEDIA_BROWSER: Kind = Kind {
    id: "MediaBrowser",
    name: "Emby / Jellyfin",
    link: "https://emby.media/",
    message: None,
    supports: &[
        AnnouncementKind::Grab,
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::HealthIssue,
        AnnouncementKind::HealthRestored,
        AnnouncementKind::ApplicationUpdate,
        AnnouncementKind::ImportComplete,
    ],
    fields: |_| {
        vec![
            Field::text("host", "Host", "The hostname or IP address of your server").required(),
            Field::number("port", "Port", "", 1..=65535, 8096),
            Field::checkbox("useSsl", "Use SSL", "Connect over HTTPS instead of HTTP", false),
            Field::text(
                "urlBase",
                "URL Base",
                "Adds a prefix to the server url, such as http://[host]:[port]/[urlBase]",
            )
            .advanced(),
            Field::password("apiKey", "API Key", "").required(),
            Field::checkbox(
                "notify",
                "Send Notifications",
                "Have Emby send notifications to configured providers. Not supported on Jellyfin.",
                false,
            ),
            Field::checkbox(
                "updateLibrary",
                "Update Library",
                "Update the library on Import, Rename & Delete?",
                true,
            ),
            Field::text(
                "mapFrom",
                "Map Paths From",
                "Path, used to alter how the path is seen compared to how the server sees it",
            )
            .advanced(),
            Field::text("mapTo", "Map Paths To", "Path as the server sees it").advanced(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if !valid_host(c.str("host")) {
            problem(&mut out, "host", "must be a host name without a path");
        }
        if !valid_url_base(c.str("urlBase")) {
            problem(&mut out, "urlBase", "must start with / and not end with one");
        }
        out
    },
    build: |settings| Ok(Box::new(MediaBrowser(Cfg(settings.clone())))),
};

struct MediaBrowser(Cfg);

/// The paths of the items of an `/Items` answer that are `title`: those that share a provider
/// id with it, else those of the same name.
fn matching_paths(answer: &Value, title: &TitleInfo) -> Vec<String> {
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    };
    let (mut by_id, mut by_name) = (Vec::new(), Vec::new());
    for item in answer["Items"].as_array().into_iter().flatten() {
        let Some(path) = item["Path"].as_str().filter(|p| !p.is_empty()) else { continue };
        let same_id = item["ProviderIds"].as_object().is_some_and(|ids| {
            ids.iter().any(|(source, id)| {
                title
                    .links
                    .get(&source.to_ascii_lowercase())
                    .is_some_and(|ours| Some(ours) == text(id).as_ref())
            })
        });
        if same_id {
            by_id.push(path.to_string());
        } else if item["Name"].as_str() == Some(title.name.as_str()) {
            by_name.push(path.to_string());
        }
    }
    let mut paths = if by_id.is_empty() { by_name } else { by_id };
    paths.sort();
    paths.dedup();
    paths
}

impl MediaBrowser {
    fn url(&self, path: &str) -> String {
        let c = &self.0;
        format!("{}{path}", net::base_url(c.flag("useSsl"), c.str("host"), c.int("port"), c.str("urlBase")))
    }

    fn authorised(&self, request: Request) -> Result<Request> {
        let key = self.0.str("apiKey");
        built(
            request
                .header("X-MediaBrowser-Token", key)
                .and_then(|r| r.header("Authorization", &format!("MediaBrowser Token=\"{key}\""))),
        )
    }

    async fn notify(&self, ctx: &Ctx, title: &str, text: &str, level: &str) -> Result<()> {
        if !self.0.flag("notify") {
            return Ok(());
        }
        let payload = json!({ "Name": title, "Description": text, "ImageUrl": "", "Level": level });
        // A shorter wait than a delivery may take, so that a server that never answers this does
        // not make the library update before it count as not sent.
        let request = self
            .authorised(
                built(Request::post(&self.url("/Notifications/Admin")))?
                    .json(&payload)
                    .map_err(Error::from)?,
            )?
            .timeout(std::time::Duration::from_secs(30));
        let answer = net::exchange(ctx, "Emby / Jellyfin", request).await?;
        match answer.status.as_u16() {
            // Asking for what the server does not have is a mistake in the settings, which must
            // not count as a failure of the server.
            404 => Err(Error::invalid(
                "the server has no function for messages (404 Not Found). Jellyfin removed it in \
                 version 10.9: turn off 'Send Notifications'",
            )),
            _ if answer.status.is_success() => Ok(()),
            _ => Err(net::failure("Emby / Jellyfin", answer.status, &answer.body)),
        }
    }

    /// The paths under which the server itself has the title, which need not be ours: it may
    /// see the library mounted elsewhere. Found by the provider ids, else by the name.
    async fn server_paths(&self, ctx: &Ctx, usage: &NotificationUse, title: &TitleInfo) -> Vec<String> {
        // Upstream looks up films and series; an artist is not a folder to the server.
        if usage.by_album() {
            return Vec::new();
        }
        let mut query = vec![
            ("recursive", "true".to_string()),
            ("includeItemTypes", usage.emby_item.to_string()),
            ("fields", "Path,ProviderIds".to_string()),
        ];
        if let Some(year) = title.year {
            query.push(("years", year.to_string()));
        }
        let found = async {
            let request = self.authorised(
                built(Request::get(&self.url("/Items")))?
                    .query(&query)
                    .timeout(std::time::Duration::from_secs(30)),
            )?;
            net::json(ctx, "Emby / Jellyfin", request).await
        };
        match found.await {
            Ok(answer) => matching_paths(&answer, title),
            Err(error) => {
                tracing::debug!(%error, "Emby / Jellyfin did not say where it has the title");
                Vec::new()
            }
        }
    }

    async fn update(&self, ctx: &Ctx, usage: &NotificationUse, title: &TitleInfo, kind: &str) -> Result<()> {
        let c = &self.0;
        let mut paths = self.server_paths(ctx, usage, title).await;
        if let Some(path) = title.path.as_deref().filter(|p| !p.is_empty()) {
            let ours = mapped(path, c.str("mapFrom"), c.str("mapTo"));
            if !paths.contains(&ours) {
                paths.push(ours);
            }
        }
        if paths.is_empty() {
            return Ok(());
        }
        let list: Vec<Value> = paths.iter().map(|path| json!({ "Path": path, "UpdateType": kind })).collect();
        let request = self.authorised(
            built(Request::post(&self.url("/Library/Media/Updated")))?
                .json(&json!({ "Updates": list }))
                .map_err(Error::from)?,
        )?;
        net::send(ctx, "Emby / Jellyfin", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for MediaBrowser {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = describe(announcement, &ctx.usage_of(announcement), &ctx.app);
        let level = match &announcement.body {
            Body::HealthIssue { issue } if issue.level == "error" => "Error",
            Body::HealthIssue { .. } => "Warning",
            _ => "Normal",
        };
        let changed = match &announcement.body {
            Body::Download { title, is_upgrade: false, .. } | Body::ImportComplete { title, .. } => {
                Some((title, "Created"))
            }
            Body::Download { title, .. } | Body::Rename { title, .. } | Body::FileDelete { title, .. } => {
                Some((title, "Modified"))
            }
            Body::TitleDelete { title, .. } => Some((title, "Deleted")),
            _ => None,
        };
        let Some((title, kind)) = changed.filter(|_| self.0.flag("updateLibrary")) else {
            return self.notify(ctx, &note.branded, &note.body, level).await;
        };
        // The library comes first and alone decides: a message neither delays nor fails it.
        let updated = self.update(ctx, &ctx.usage_of(announcement), title, kind).await;
        if let Err(error) = self.notify(ctx, &note.branded, &note.body, level).await {
            tracing::warn!(%error, "Emby / Jellyfin did not take a message");
        }
        updated
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let request = self.authorised(built(Request::get(&self.url("/System/Configuration")))?)?;
        let answer = net::exchange(ctx, "Emby / Jellyfin", request).await?;
        if answer.status.as_u16() == 401 || answer.status.as_u16() == 403 {
            return Err(Error::Authentication {
                service: "Emby / Jellyfin".into(),
                message: "the API key is not accepted".into(),
            });
        }
        if !answer.status.is_success() {
            return Err(net::failure("Emby / Jellyfin", answer.status, &answer.body));
        }
        self.notify(
            ctx,
            &format!("{} - Test Notification", ctx.app.name),
            &format!("This is a test message from {}", ctx.app.name),
            "Normal",
        )
        .await
    }
}

// ----- Subsonic -----------------------------------------------------------------------------

pub const SUBSONIC: Kind = Kind {
    id: "Subsonic",
    name: "Subsonic",
    link: "http://subsonic.org/",
    message: None,
    supports: &[
        AnnouncementKind::Grab,
        AnnouncementKind::ImportComplete,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleAdded,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::ItemDelete,
        AnnouncementKind::HealthIssue,
        AnnouncementKind::Retag,
    ],
    fields: |_| {
        vec![
            Field::text("host", "Host", "").required(),
            Field::number("port", "Port", "", 1..=65535, 4040),
            Field::text(
                "urlBase",
                "URL Base",
                "Adds a prefix to the Subsonic url, e.g. http://[host]:[port]/[urlBase]/rest",
            )
            .advanced(),
            Field::text("username", "Username", ""),
            Field::password("password", "Password", ""),
            Field::checkbox("notify", "Notify with Chat Message", "", false),
            Field::checkbox("updateLibrary", "Update Library", "Update Library on Download & Rename?", false),
            Field::checkbox("useSsl", "Use SSL", "Connect to Subsonic over HTTPS instead of HTTP", false),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if !valid_host(c.str("host")) {
            problem(&mut out, "host", "must be a host name without a path");
        }
        if !valid_url_base(c.str("urlBase")) {
            problem(&mut out, "urlBase", "must start with / and not end with one");
        }
        out
    },
    build: |settings| Ok(Box::new(Subsonic(Cfg(settings.clone())))),
};

struct Subsonic(Cfg);

impl Subsonic {
    /// A call of the Subsonic API. The password travels as a salted token (API 1.13 and
    /// later) rather than in clear in the address; answers are asked for as JSON.
    fn request(&self, method: &str, query: &[(&str, &str)]) -> Result<Request> {
        let c = &self.0;
        let mut url = format!(
            "{}/rest/{method}?f=json&c={}&v=1.15.0",
            net::base_url(c.flag("useSsl"), c.str("host"), c.int("port"), c.str("urlBase")),
            url_encoded("Mediarr"),
        );
        let user = c.str("username");
        if !user.trim().is_empty() {
            let mut seed = [0u8; 12];
            getrandom::fill(&mut seed).map_err(|e| Error::invalid(e.to_string()))?;
            let salt: String = seed.iter().map(|b| format!("{b:02x}")).collect();
            let token = md5::Md5::digest(format!("{}{salt}", c.str("password")).as_bytes());
            let token: String = token.iter().map(|b| format!("{b:02x}")).collect();
            url.push_str(&format!("&u={}&t={token}&s={salt}", url_encoded(user)));
        }
        for (key, value) in query {
            url.push_str(&format!("&{key}={}", url_encoded(value)));
        }
        built(Request::get(&url))
    }

    /// Sends a call and reads Subsonic's own verdict, which arrives with status 200 either way.
    async fn call(&self, ctx: &Ctx, method: &str, query: &[(&str, &str)]) -> Result<Value> {
        let answer = net::send(ctx, "Subsonic", self.request(method, query)?).await?;
        let body = answer.json("Subsonic")?;
        let response = body
            .get("subsonic-response")
            .ok_or_else(|| Error::service("Subsonic", "Invalid Response, Check Server Settings"))?;
        if response.get("status").and_then(Value::as_str) == Some("ok") {
            return Ok(response.clone());
        }
        let error = response.get("error");
        let message = error
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("Subsonic returned error, check settings")
            .to_string();
        match error.and_then(|e| e.get("code")).and_then(Value::as_i64) {
            Some(40) | Some(41) => Err(Error::Authentication { service: "Subsonic".into(), message }),
            _ => Err(Error::service("Subsonic", message)),
        }
    }

    async fn notify(&self, ctx: &Ctx, header: &str, text: &str) -> Result<()> {
        if !self.0.flag("notify") {
            return Ok(());
        }
        self.call(ctx, "addChatMessage", &[("message", &format!("{header} - {text}"))]).await.map(drop)
    }

    async fn scan(&self, ctx: &Ctx) -> Result<()> {
        if !self.0.flag("updateLibrary") {
            return Ok(());
        }
        self.call(ctx, "startScan", &[]).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Subsonic {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = describe(announcement, &ctx.usage_of(announcement), &ctx.app);
        match &announcement.body {
            Body::ImportComplete { .. } => {
                let notified = self.notify(ctx, &note.branded, &note.body).await;
                notified.and(self.scan(ctx).await)
            }
            Body::Rename { .. } => self.scan(ctx).await,
            _ => self.notify(ctx, &note.branded, &note.body).await,
        }
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let answer = self.call(ctx, "ping", &[]).await?;
        if answer.get("version").and_then(Value::as_str).is_none() {
            return Err(Error::service("Subsonic", "Could not read version from Subsonic"));
        }
        self.notify(
            ctx,
            &format!("{} - Test Notification", ctx.app.name),
            "Success! Subsonic has been successfully configured!",
        )
        .await
    }
}

// ----- Kodi ---------------------------------------------------------------------------------

pub const XBMC: Kind = Kind {
    id: "Xbmc",
    name: "Kodi",
    link: "https://kodi.tv/",
    message: None,
    supports: &[
        AnnouncementKind::Grab,
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::HealthIssue,
        AnnouncementKind::HealthRestored,
        AnnouncementKind::ApplicationUpdate,
        AnnouncementKind::ManualInteractionRequired,
        AnnouncementKind::ImportComplete,
    ],
    fields: |_| {
        vec![
            Field::text("host", "Host", "").required(),
            Field::number("port", "Port", "", 1..=65535, 8080),
            Field::checkbox("useSsl", "Use SSL", "Connect over HTTPS instead of HTTP", false),
            Field::text(
                "urlBase",
                "URL Base",
                "Adds a prefix to the Kodi json-rpc url, e.g. http://[host]:[port]/[urlBase]/jsonrpc",
            )
            .advanced(),
            Field::text("username", "Username", ""),
            Field::password("password", "Password", ""),
            Field::number(
                "displayTime",
                "Display Time",
                "How long the notification will be displayed for (In seconds)",
                1..=3600,
                5,
            ),
            Field::checkbox("notify", "GUI Notification", "Show a notification in Kodi", false),
            Field::checkbox("updateLibrary", "Update Library", "Update library on Import & Rename?", false),
            Field::checkbox("cleanLibrary", "Clean Library", "Clean library after update?", false),
            Field::checkbox(
                "alwaysUpdate",
                "Always Update",
                "Update the library even when a video is playing",
                false,
            ),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if !valid_host(c.str("host")) {
            problem(&mut out, "host", "must be a host name without a path");
        }
        if !valid_url_base(c.str("urlBase")) {
            problem(&mut out, "urlBase", "must start with / and not end with one");
        }
        out
    },
    build: |settings| Ok(Box::new(Xbmc(Cfg(settings.clone())))),
};

struct Xbmc(Cfg);

impl Xbmc {
    async fn rpc(&self, ctx: &Ctx, method: &str, params: Value) -> Result<Value> {
        let c = &self.0;
        let url = format!(
            "{}/jsonrpc",
            net::base_url(c.flag("useSsl"), c.str("host"), c.int("port"), c.str("urlBase"))
        );
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params, "id": 10 });
        let mut request = built(Request::post(&url))?.json(&body).map_err(Error::from)?;
        if !c.str("username").is_empty() {
            request =
                built(request.header("Authorization", &net::basic(c.str("username"), c.str("password"))))?;
        }
        let answer = net::json(ctx, "Kodi", request).await?;
        if let Some(error) = answer.get("error").filter(|e| !e.is_null()) {
            return Err(Error::service("Kodi", error["message"].as_str().unwrap_or("the request failed")));
        }
        Ok(answer["result"].clone())
    }

    async fn show(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        if !self.0.flag("notify") {
            return Ok(());
        }
        self.rpc(
            ctx,
            "GUI.ShowNotification",
            json!({ "title": title, "message": text, "displaytime": self.0.int("displayTime").max(1) * 1000 }),
        )
        .await
        .map(drop)
    }

    async fn update(&self, ctx: &Ctx, usage: &NotificationUse, title: &TitleInfo) -> Result<()> {
        let c = &self.0;
        if !c.flag("updateLibrary") {
            return Ok(());
        }
        // Kodi keeps music in a library of its own.
        let music = usage.kodi.is_some_and(|k| k.method.starts_with("AudioLibrary."));
        let (library, playing) = if music { ("AudioLibrary", "audio") } else { ("VideoLibrary", "video") };
        if !c.flag("alwaysUpdate") {
            let players = self.rpc(ctx, "Player.GetActivePlayers", json!({})).await?;
            if players.as_array().is_some_and(|p| p.iter().any(|p| p["type"].as_str() == Some(playing))) {
                return Ok(());
            }
        }
        let directory = match usage.kodi {
            Some(kodi) if music => self.artist_source(ctx, kodi, title).await,
            Some(kodi) => self.video_folder(ctx, kodi, title).await?,
            None => None,
        };
        let params = match directory {
            Some(dir) => json!({ "directory": dir }),
            None => json!({}),
        };
        self.rpc(ctx, &format!("{library}.Scan"), params).await?;
        if c.flag("cleanLibrary") {
            self.rpc(ctx, &format!("{library}.Clean"), json!({})).await?;
        }
        Ok(())
    }

    /// The folder a scan of the title looks in. Kodi lists a show by its folder and a movie
    /// by its video file, and its paths are those of its own system, with either slash.
    async fn video_folder(&self, ctx: &Ctx, kodi: KodiLibrary, title: &TitleInfo) -> Result<Option<String>> {
        let Some(wanted) = title.links.get(kodi.source) else { return Ok(None) };
        let listed = self.rpc(ctx, kodi.method, json!({ "properties": [kodi.identifier, "file"] })).await?;
        Ok(listed[kodi.list]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry[kodi.identifier].as_str() == Some(wanted.as_str()))
            .and_then(|entry| entry["file"].as_str())
            .and_then(|file| {
                if kodi.method == "VideoLibrary.GetTvShows" {
                    Some(file.to_string())
                } else {
                    file.rfind(['/', '\\']).map(|at| file[..=at].to_string())
                }
            }))
    }

    /// The source of Kodi's music library that holds the artist. Artists have no folder of
    /// their own there, and their identifiers come as a list. Without an answer the whole
    /// library is scanned, so what goes wrong here does not stop the scan.
    async fn artist_source(&self, ctx: &Ctx, kodi: KodiLibrary, title: &TitleInfo) -> Option<String> {
        let found = async {
            let properties = json!({ "properties": [kodi.identifier, "sourceid"] });
            let listed = self.rpc(ctx, kodi.method, properties).await?;
            let wanted = title.links.get(kodi.source);
            let artists = listed[kodi.list].as_array().map(Vec::as_slice).unwrap_or_default();
            let artist = artists
                .iter()
                .find(|entry| wanted.is_some_and(|w| entry[kodi.identifier][0].as_str() == Some(w.as_str())))
                .or_else(|| {
                    artists.iter().find(|entry| entry["label"].as_str() == Some(title.name.as_str()))
                });
            // An artist spread over several sources may get the new files in any of them.
            let source = artist
                .and_then(|entry| entry["sourceid"].as_array())
                .filter(|sources| sources.len() == 1)
                .and_then(|sources| sources[0].as_i64());
            let Some(source) = source else { return Ok(None) };
            let sources = self.rpc(ctx, "AudioLibrary.GetSources", json!({ "properties": ["file"] })).await?;
            let file = sources["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["sourceid"].as_i64() == Some(source))
                .and_then(|s| s["file"].as_str());
            Ok::<_, Error>(file.map(str::to_string))
        };
        found.await.unwrap_or_else(|error| {
            tracing::debug!(%error, "Kodi did not say where it has the artist");
            None
        })
    }
}

#[async_trait::async_trait]
impl Target for Xbmc {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let usage = ctx.usage_of(announcement);
        let note = describe(announcement, &usage, &ctx.app);
        let shown = self.show(ctx, &note.branded, &note.body).await;
        let library = match &announcement.body {
            Body::Download { title, .. }
            | Body::ImportComplete { title, .. }
            | Body::Rename { title, .. }
            | Body::FileDelete { title, .. }
            | Body::TitleDelete { title, .. } => self.update(ctx, &usage, title).await,
            _ => Ok(()),
        };
        shown.and(library)
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let title = format!("{} - Test Notification", ctx.app.name);
        let text = format!("This is a test message from {}", ctx.app.name);
        self.rpc(
            ctx,
            "GUI.ShowNotification",
            json!({ "title": title, "message": text, "displaytime": self.0.int("displayTime").max(1) * 1000 }),
        )
        .await
        .map(drop)
    }
}

// ----- Synology -----------------------------------------------------------------------------

const SYNOINDEX: &str = "/usr/syno/bin/synoindex";

pub const SYNOLOGY: Kind = Kind {
    id: "SynologyIndexer",
    name: "Synology Indexer",
    link: "https://www.synology.com",
    message: None,
    supports: &[
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::ImportComplete,
    ],
    fields: |_| {
        vec![Field::checkbox(
            "updateLibrary",
            "Update Library",
            "Update the library on Import & Rename?",
            true,
        )]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Synology(Cfg(settings.clone())))),
};

struct Synology(Cfg);

impl Synology {
    async fn index(&self, ctx: &Ctx, flag: &str, path: &str) -> Result<()> {
        if path.is_empty() {
            return Ok(());
        }
        let output = ctx
            .fs
            .run_program(
                Path::new(SYNOINDEX),
                Program::new().arg(flag).arg(path).timeout(std::time::Duration::from_secs(60)),
            )
            .await?;
        if output.success() {
            Ok(())
        } else {
            Err(Error::service("synoindex", format!("{flag} {path} failed: {}", output.stderr_text().trim())))
        }
    }
}

#[async_trait::async_trait]
impl Target for Synology {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if !self.0.flag("updateLibrary") {
            return Ok(());
        }
        match &announcement.body {
            Body::Download { title, file, deleted_files, .. } => {
                for old in deleted_files {
                    self.index(ctx, "-d", &old.path).await?;
                }
                self.index(ctx, "-A", title.path.as_deref().unwrap_or("")).await?;
                self.index(ctx, "-a", &file.path).await
            }
            Body::ImportComplete { title, files, .. } => {
                self.index(ctx, "-A", title.path.as_deref().unwrap_or("")).await?;
                for file in files {
                    self.index(ctx, "-a", &file.path).await?;
                }
                Ok(())
            }
            Body::Rename { title, .. } => self.index(ctx, "-A", title.path.as_deref().unwrap_or("")).await,
            Body::FileDelete { file, .. } => self.index(ctx, "-d", &file.path).await,
            Body::TitleDelete { title, deleted_files, .. } if *deleted_files => {
                self.index(ctx, "-D", title.path.as_deref().unwrap_or("")).await
            }
            _ => Ok(()),
        }
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        if !cfg!(target_os = "linux") {
            return Err(Error::invalid("Synology Indexer: only works on Linux"));
        }
        if !ctx.fs.exists(Path::new(SYNOINDEX)).await {
            return Err(Error::invalid(format!(
                "Synology Indexer: {SYNOINDEX} was not found; this is not a Synology system"
            )));
        }
        Ok(())
    }
}
