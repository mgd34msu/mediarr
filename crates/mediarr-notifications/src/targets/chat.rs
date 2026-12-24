//! Chat rooms and home services Mediarr writes to itself, without Apprise: Mattermost,
//! Rocket.Chat, Google Chat, Microsoft Teams, Matrix, Home Assistant, Bark and Mastodon.
//! Each says what happened in a title and a line of text; request notices add the page of the
//! request in the application.

use mediarr_core::announce::{Announcement, Body};
use mediarr_http::{Method, Request};
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field};
use crate::message::{describe, page, poster};
use crate::model::{COMMON, Ctx, Kind, Target};
use crate::net::{self, built};

type Problems = Vec<(String, String)>;

/// What a message says: a title, the text, a page to open and a picture, when there are any.
struct Said {
    title: String,
    text: String,
    url: Option<String>,
    image: Option<String>,
}

fn said(ctx: &Ctx, announcement: &Announcement) -> Said {
    if let Body::Request { notice } = &announcement.body {
        return Said {
            title: format!("{} - {}", notice.event.label(), notice.subject),
            text: crate::request::text(notice),
            url: Some(crate::request::link(ctx, notice)),
            image: crate::request::image(ctx, notice),
        };
    }
    let usage = ctx.usage_of(announcement);
    let note = describe(announcement, &usage, &ctx.app);
    let title = announcement.title();
    Said {
        title: note.branded,
        text: note.body,
        url: title.and_then(|t| page(t, &usage)),
        image: title.and_then(poster).map(str::to_string),
    }
}

fn test_said(ctx: &Ctx) -> Said {
    Said {
        title: format!("{} - Test Notification", ctx.app_title()),
        text: format!("This is a test message from {}", ctx.app_title()),
        url: None,
        image: None,
    }
}

fn no_rules(_: &Value) -> Problems {
    Vec::new()
}

async fn post_json(ctx: &Ctx, service: &str, url: &str, body: &Value, auth: Option<String>) -> Result<()> {
    let mut request = built(Request::post(url))?.json(body).map_err(Error::from)?;
    if let Some(auth) = auth {
        request = built(request.header("Authorization", &auth))?;
    }
    net::send(ctx, service, request).await.map(drop)
}

/// `text` with the marks taken apart by which a room calls people: `@all`, `<!channel>`,
/// `<users/all>`. What a user writes into an issue would else call everyone in it.
fn without_calls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        out.push(c);
        let after = &text[at + c.len_utf8()..];
        let calls = match c {
            // Not the one inside an email address.
            '@' => !before.is_alphanumeric() && after.starts_with(char::is_alphanumeric),
            '<' => after.starts_with('!') || after.starts_with("users/"),
            _ => false,
        };
        if calls {
            // A space of no width.
            out.push('\u{200B}');
        }
        before = c;
    }
    out
}

fn lines(said: &Said, markdown: bool) -> String {
    let (title, body) = (without_calls(&said.title), without_calls(&said.text));
    let mut text = if markdown { format!("**{title}**\n{body}") } else { format!("{title}\n{body}") };
    if let Some(url) = &said.url {
        text.push('\n');
        text.push_str(url);
    }
    text
}

// ----- Mattermost ---------------------------------------------------------------------------

pub const MATTERMOST: Kind = Kind {
    id: "Mattermost",
    name: "Mattermost",
    link: "https://mattermost.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url("webHookUrl", "Webhook URL", "The incoming webhook of the channel")
                .required()
                .secret()
                .link("https://developers.mattermost.com/integrate/webhooks/incoming/"),
            Field::text("username", "Username", "The name the messages are posted under"),
            Field::url("iconUrl", "Icon URL", "The picture the messages are posted with"),
            Field::text("channel", "Channel", "Post into this channel instead of the webhook's own"),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(Mattermost(Cfg(settings.clone())))),
};

struct Mattermost(Cfg);

impl Mattermost {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let mut body = json!({ "text": lines(said, true) });
        for (key, field) in [("username", "username"), ("icon_url", "iconUrl"), ("channel", "channel")] {
            if !c.text(field).is_empty() {
                body[key] = c.text(field).into();
            }
        }
        if let Some(image) = &said.image {
            body["attachments"] = json!([{ "fallback": said.title, "thumb_url": image }]);
        }
        post_json(ctx, "Mattermost", c.str("webHookUrl"), &body, None).await
    }
}

#[async_trait::async_trait]
impl Target for Mattermost {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Rocket.Chat --------------------------------------------------------------------------

pub const ROCKET_CHAT: Kind = Kind {
    id: "RocketChat",
    name: "Rocket.Chat",
    link: "https://www.rocket.chat/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url("webHookUrl", "Webhook URL", "The incoming webhook integration of the room")
                .required()
                .secret()
                .link("https://docs.rocket.chat/use-rocket.chat/workspace-administration/integrations"),
            Field::text("alias", "Alias", "The name the messages are posted under"),
            Field::url("avatar", "Avatar", "The picture the messages are posted with"),
            Field::text("channel", "Channel", "Post into this channel or to this user (#room or @user)"),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(RocketChat(Cfg(settings.clone())))),
};

struct RocketChat(Cfg);

impl RocketChat {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let mut body = json!({ "text": lines(said, false) });
        for (key, field) in [("alias", "alias"), ("avatar", "avatar"), ("channel", "channel")] {
            if !c.text(field).is_empty() {
                body[key] = c.text(field).into();
            }
        }
        if let Some(image) = &said.image {
            body["attachments"] = json!([{ "title": said.title, "image_url": image }]);
        }
        post_json(ctx, "Rocket.Chat", c.str("webHookUrl"), &body, None).await
    }
}

#[async_trait::async_trait]
impl Target for RocketChat {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Google Chat --------------------------------------------------------------------------

pub const GOOGLE_CHAT: Kind = Kind {
    id: "GoogleChat",
    name: "Google Chat",
    link: "https://chat.google.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url("webHookUrl", "Webhook URL", "The webhook of the space, with its key and token")
                .required()
                .secret()
                .link("https://developers.google.com/workspace/chat/quickstart/webhooks"),
            Field::text("threadKey", "Thread Key", "Keep the messages in one thread of this name").advanced(),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(GoogleChat(Cfg(settings.clone())))),
};

struct GoogleChat(Cfg);

impl GoogleChat {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let mut url = c.text("webHookUrl");
        if !c.text("threadKey").is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str("messageReplyOption=REPLY_MESSAGE_FALLBACK_TO_NEW_THREAD&threadKey=");
            url.extend(url::form_urlencoded::byte_serialize(c.text("threadKey").as_bytes()));
        }
        let mut text = format!("*{}*\n{}", without_calls(&said.title), without_calls(&said.text));
        if let Some(url) = &said.url {
            text.push('\n');
            text.push_str(url);
        }
        let body = json!({ "text": text });
        post_json(ctx, "Google Chat", &url, &body, None).await
    }
}

#[async_trait::async_trait]
impl Target for GoogleChat {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Microsoft Teams (Workflows) ----------------------------------------------------------

pub const TEAMS: Kind = Kind {
    id: "MicrosoftTeams",
    name: "Microsoft Teams",
    link: "https://www.microsoft.com/microsoft-teams",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url(
                "webHookUrl",
                "Workflow URL",
                "The address of a Teams workflow that posts a card to a channel when a webhook request is received",
            )
            .required()
                .secret()
            .link("https://support.microsoft.com/office/create-incoming-webhooks-with-workflows-for-microsoft-teams-8ae491c7-0394-4861-ba59-055e33f75498"),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(Teams(Cfg(settings.clone())))),
};

struct Teams(Cfg);

impl Teams {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let mut card_body = vec![
            json!({ "type": "TextBlock", "text": said.title, "weight": "Bolder", "size": "Medium", "wrap": true }),
            json!({ "type": "TextBlock", "text": said.text, "wrap": true }),
        ];
        if let Some(image) = &said.image {
            card_body.push(json!({ "type": "Image", "url": image, "size": "Medium" }));
        }
        let mut card = json!({
            "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
            "type": "AdaptiveCard",
            "version": "1.4",
            "body": card_body,
        });
        if let Some(url) = &said.url {
            card["actions"] = json!([{ "type": "Action.OpenUrl", "title": "Open", "url": url }]);
        }
        let body = json!({
            "type": "message",
            "attachments": [{ "contentType": "application/vnd.microsoft.card.adaptive", "content": card }],
        });
        post_json(ctx, "Microsoft Teams", self.0.str("webHookUrl"), &body, None).await
    }
}

#[async_trait::async_trait]
impl Target for Teams {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Matrix -------------------------------------------------------------------------------

pub const MATRIX: Kind = Kind {
    id: "Matrix",
    name: "Matrix",
    link: "https://matrix.org/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url(
                "homeserver",
                "Homeserver",
                "The address of the homeserver, such as https://matrix.example.org",
            )
            .required(),
            Field::password("accessToken", "Access Token", "The access token of the account that posts")
                .required(),
            Field::text("roomId", "Room ID", "The room to post in, such as !abcdef:example.org").required(),
            Field::select(
                "msgType",
                "Message Type",
                "",
                &[("m.text", "Text"), ("m.notice", "Notice")],
                "m.notice",
            ),
        ]
    },
    validate: |settings| {
        let room = Cfg(settings.clone()).text("roomId");
        if !room.is_empty() && !(room.starts_with('!') || room.starts_with('#')) {
            return vec![("roomId".into(), "starts with ! (a room id) or # (an alias)".into())];
        }
        Vec::new()
    },
    build: |settings| Ok(Box::new(Matrix(Cfg(settings.clone())))),
};

struct Matrix(Cfg);

fn segment(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20")
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl Matrix {
    async fn room(&self, ctx: &Ctx, base: &str) -> Result<String> {
        let room = self.0.text("roomId");
        if !room.starts_with('#') {
            return Ok(room);
        }
        let request =
            built(Request::get(&format!("{base}/_matrix/client/v3/directory/room/{}", segment(&room))))?
                .header("Authorization", &format!("Bearer {}", self.0.str("accessToken")))
                .map_err(Error::from)?;
        let answer = net::json(ctx, "Matrix", request).await?;
        answer["room_id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| Error::invalid(format!("Matrix: the room {room} was not found")))
    }

    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let base = c.text("homeserver").trim_end_matches('/').to_string();
        let room = self.room(ctx, &base).await?;
        let mut formatted =
            format!("<strong>{}</strong><br>{}", html(&said.title), html(&said.text).replace('\n', "<br>"));
        if let Some(url) = &said.url {
            formatted.push_str(&format!("<br><a href=\"{}\">{}</a>", html(url), html(url)));
        }
        let body = json!({
            "msgtype": c.str("msgType"),
            "body": lines(said, false),
            "format": "org.matrix.custom.html",
            "formatted_body": formatted,
        });
        let txn = format!("mediarr{}", mediarr_db::now().timestamp_nanos_opt().unwrap_or_default());
        let url = format!("{base}/_matrix/client/v3/rooms/{}/send/m.room.message/{txn}", segment(&room));
        let request = built(Request::new(Method::PUT, &url))?
            .json(&body)
            .and_then(|r| r.header("Authorization", &format!("Bearer {}", c.str("accessToken"))))
            .map_err(Error::from)?;
        net::send(ctx, "Matrix", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Matrix {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Home Assistant -----------------------------------------------------------------------

pub const HOME_ASSISTANT: Kind = Kind {
    id: "HomeAssistant",
    name: "Home Assistant",
    link: "https://www.home-assistant.io/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url(
                "server",
                "Server",
                "The address of Home Assistant, such as http://homeassistant.local:8123",
            )
            .required(),
            Field::password(
                "accessToken",
                "Long-Lived Access Token",
                "Made in the profile of a Home Assistant user",
            )
            .required()
            .link("https://developers.home-assistant.io/docs/auth_api/#long-lived-access-token"),
            Field::text(
                "service",
                "Notify Service",
                "A notify service to call, such as mobile_app_my_phone; empty for a persistent notification",
            ),
        ]
    },
    validate: |settings| {
        let service = Cfg(settings.clone()).text("service");
        if !service.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
            return vec![("service".into(), "is the name of a notify service: letters, digits and _".into())];
        }
        Vec::new()
    },
    build: |settings| Ok(Box::new(HomeAssistant(Cfg(settings.clone())))),
};

struct HomeAssistant(Cfg);

impl HomeAssistant {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let base = c.text("server").trim_end_matches('/').to_string();
        let service = c.text("service");
        let service = service.trim_start_matches("notify.");
        let (url, body) = if service.is_empty() {
            (
                format!("{base}/api/services/persistent_notification/create"),
                json!({
                    "title": said.title,
                    "message": format!("{}{}", said.text, said.url.as_ref().map(|u| format!("\n{u}")).unwrap_or_default()),
                }),
            )
        } else {
            let mut body = json!({ "title": said.title, "message": said.text });
            let mut data = serde_json::Map::new();
            if let Some(url) = &said.url {
                data.insert("url".into(), url.clone().into());
                data.insert("clickAction".into(), url.clone().into());
            }
            if let Some(image) = &said.image {
                data.insert("image".into(), image.clone().into());
            }
            if !data.is_empty() {
                body["data"] = Value::Object(data);
            }
            (format!("{base}/api/services/notify/{service}"), body)
        };
        post_json(ctx, "Home Assistant", &url, &body, Some(format!("Bearer {}", c.str("accessToken")))).await
    }
}

#[async_trait::async_trait]
impl Target for HomeAssistant {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Bark ---------------------------------------------------------------------------------

pub const BARK: Kind = Kind {
    id: "Bark",
    name: "Bark",
    link: "https://bark.day.app/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url("server", "Server", "The Bark server, https://api.day.app or one of your own")
                .default_value("https://api.day.app")
                .required(),
            Field::password("deviceKey", "Device Key", "The key the Bark app shows").required(),
            Field::text("group", "Group", "Group the messages under this name"),
            Field::text("sound", "Sound", "The name of a Bark sound"),
            Field::select(
                "level",
                "Level",
                "",
                &[
                    ("active", "Active"),
                    ("timeSensitive", "Time sensitive"),
                    ("passive", "Passive"),
                    ("critical", "Critical"),
                ],
                "active",
            ),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(Bark(Cfg(settings.clone())))),
};

struct Bark(Cfg);

impl Bark {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let base = c.text("server").trim_end_matches('/').to_string();
        let mut body = json!({
            "device_key": c.str("deviceKey"),
            "title": said.title,
            "body": said.text,
            "level": c.str("level"),
        });
        for key in ["group", "sound"] {
            if !c.text(key).is_empty() {
                body[key] = c.text(key).into();
            }
        }
        if let Some(url) = &said.url {
            body["url"] = url.clone().into();
        }
        if let Some(image) = &said.image {
            body["icon"] = image.clone().into();
        }
        post_json(ctx, "Bark", &format!("{base}/push"), &body, None).await
    }
}

#[async_trait::async_trait]
impl Target for Bark {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}

// ----- Mastodon -----------------------------------------------------------------------------

pub const MASTODON: Kind = Kind {
    id: "Mastodon",
    name: "Mastodon",
    link: "https://joinmastodon.org/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url(
                "server",
                "Server",
                "The address of the Mastodon server, such as https://mastodon.social",
            )
            .required(),
            Field::password(
                "accessToken",
                "Access Token",
                "The token of an application of the account, with the write:statuses scope",
            )
            .required(),
            Field::select(
                "visibility",
                "Visibility",
                "",
                &[
                    ("direct", "Mentioned people only"),
                    ("private", "Followers only"),
                    ("unlisted", "Unlisted"),
                    ("public", "Public"),
                ],
                "private",
            ),
        ]
    },
    validate: no_rules,
    build: |settings| Ok(Box::new(Mastodon(Cfg(settings.clone())))),
};

struct Mastodon(Cfg);

impl Mastodon {
    async fn push(&self, ctx: &Ctx, said: &Said) -> Result<()> {
        let c = &self.0;
        let base = c.text("server").trim_end_matches('/').to_string();
        let status = crate::targets::cut_text(&lines(said, false), 500);
        let body = json!({ "status": status, "visibility": c.str("visibility") });
        post_json(
            ctx,
            "Mastodon",
            &format!("{base}/api/v1/statuses"),
            &body,
            Some(format!("Bearer {}", c.str("accessToken"))),
        )
        .await
    }
}

#[async_trait::async_trait]
impl Target for Mastodon {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        self.push(ctx, &said(ctx, announcement)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, &test_said(ctx)).await
    }
}
