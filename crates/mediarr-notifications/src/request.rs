//! Notices of the request platform: what a request or an issue looks like in each service, and
//! how a notice also reaches each user the way they chose (upstream Seerr's notification
//! agents).
//!
//! A notification set to send request notices tells its own channel, as for any announcement.
//! Some kinds can also reach a person: email goes to each user's address, Telegram to each
//! user's chat, Pushover and Pushbullet to each user's own keys, Discord mentions each user,
//! and Web Push goes only to the browsers of the users. [`personal_settings`] makes the
//! settings a kind is sent with for one user.

use mediarr_core::announce::{NoticeRecipient, NoticeUser, NotificationType, RecipientRole, RequestNotice};
use serde_json::{Map, Value, json};

use crate::model::Ctx;

/// Upstream Seerr's colours of Discord embeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedColor {
    Default = 0,
    Aqua = 1752220,
    Green = 3066993,
    Blue = 3447003,
    Purple = 10181046,
    Gold = 15844367,
    Orange = 15105570,
    Red = 15158332,
    Grey = 9807270,
    DarkerGrey = 8359053,
    Navy = 3426654,
    DarkAqua = 1146986,
    DarkGreen = 2067276,
    DarkBlue = 2123412,
    DarkPurple = 7419530,
    DarkGold = 12745742,
    DarkOrange = 11027200,
    DarkRed = 10038562,
    DarkGrey = 9936031,
    LightGrey = 12370112,
    DarkNavy = 2899536,
    LuminousVividPink = 16580705,
    DarkVividPink = 12320855,
}

impl EmbedColor {
    /// Every colour, by upstream's name, for the colour choice of a form.
    pub const ALL: [(&'static str, EmbedColor); 23] = [
        ("DEFAULT", EmbedColor::Default),
        ("AQUA", EmbedColor::Aqua),
        ("GREEN", EmbedColor::Green),
        ("BLUE", EmbedColor::Blue),
        ("PURPLE", EmbedColor::Purple),
        ("GOLD", EmbedColor::Gold),
        ("ORANGE", EmbedColor::Orange),
        ("RED", EmbedColor::Red),
        ("GREY", EmbedColor::Grey),
        ("DARKER_GREY", EmbedColor::DarkerGrey),
        ("NAVY", EmbedColor::Navy),
        ("DARK_AQUA", EmbedColor::DarkAqua),
        ("DARK_GREEN", EmbedColor::DarkGreen),
        ("DARK_BLUE", EmbedColor::DarkBlue),
        ("DARK_PURPLE", EmbedColor::DarkPurple),
        ("DARK_GOLD", EmbedColor::DarkGold),
        ("DARK_ORANGE", EmbedColor::DarkOrange),
        ("DARK_RED", EmbedColor::DarkRed),
        ("DARK_GREY", EmbedColor::DarkGrey),
        ("LIGHT_GREY", EmbedColor::LightGrey),
        ("DARK_NAVY", EmbedColor::DarkNavy),
        ("LUMINOUS_VIVID_PINK", EmbedColor::LuminousVividPink),
        ("DARK_VIVID_PINK", EmbedColor::DarkVividPink),
    ];

    pub fn value(self) -> i64 {
        self as i64
    }

    pub fn named(name: &str) -> Option<EmbedColor> {
        Self::ALL.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, c)| *c)
    }

    /// The colour upstream gives an event.
    pub fn of(event: NotificationType) -> EmbedColor {
        match event {
            NotificationType::RequestPending | NotificationType::IssueComment => EmbedColor::Orange,
            NotificationType::RequestApproved
            | NotificationType::RequestAutoApproved
            | NotificationType::RequestAutoRequested => EmbedColor::Purple,
            NotificationType::RequestAvailable | NotificationType::IssueResolved => EmbedColor::Green,
            NotificationType::RequestDeclined
            | NotificationType::RequestFailed
            | NotificationType::IssueCreated
            | NotificationType::IssueReopened => EmbedColor::Red,
            NotificationType::TestNotification => EmbedColor::DarkPurple,
        }
    }
}

/// The options of a colour choice: every colour by upstream's name.
pub fn color_options() -> Vec<(&'static str, &'static str)> {
    EmbedColor::ALL.iter().map(|(name, _)| (*name, *name)).collect()
}

/// The ways of delivery a user chooses events for, as stored with each kind of target.
pub fn agent_of(kind: &str) -> Option<&'static str> {
    match kind {
        "Email" | "MailGun" | "SendGrid" => Some("email"),
        "Discord" => Some("discord"),
        "Telegram" => Some("telegram"),
        "Pushover" => Some("pushover"),
        "PushBullet" => Some("pushbullet"),
        "WebPush" => Some("webpush"),
        _ => None,
    }
}

/// The notice for trying the settings of a service, for `user`.
pub fn test_notice(ctx: &Ctx, recipient: Option<NoticeRecipient>) -> RequestNotice {
    RequestNotice {
        event: NotificationType::TestNotification,
        subject: "Test Notification".into(),
        message: format!(
            "Check check, 1, 2, 3. Are we coming in clear? This is a test from {}.",
            ctx.app_title()
        ),
        link: Some("/".into()),
        recipients: recipient.into_iter().collect(),
        ..RequestNotice::default()
    }
}

/// An address of the interface, made whole: `/requests` becomes `https://media.example/requests`.
pub fn absolute(ctx: &Ctx, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let base = ctx.app_url();
    let base = base.trim_end_matches('/');
    if path.starts_with('/') { format!("{base}{path}") } else { format!("{base}/{path}") }
}

/// Where TMDB serves posters as they were uploaded, and in the size a message has use for.
const TMDB_ORIGINAL: &str = "https://image.tmdb.org/t/p/original/";
const TMDB_POSTER: &str = "https://image.tmdb.org/t/p/w600_and_h900_bestv2/";

/// The poster of the notice, at an address a service can fetch.
pub fn image(ctx: &Ctx, notice: &RequestNotice) -> Option<String> {
    let image = notice.image.as_deref().filter(|i| !i.is_empty())?;
    let path = image.trim_start_matches('/');
    let path = path.strip_prefix("api/v1/").unwrap_or(path);
    // The application's own copy is served to signed-in users only, which a service is not:
    // it is given the address of the provider, which the address of the copy names.
    match path.strip_prefix("metadata/image?") {
        Some(query) => url::form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "url")
            .map(|(_, url)| url.into_owned())
            .filter(|url| url.starts_with("http://") || url.starts_with("https://")),
        None => Some(absolute(ctx, image)),
    }
    .map(|url| match url.strip_prefix(TMDB_ORIGINAL) {
        Some(file) => format!("{TMDB_POSTER}{file}"),
        None => url,
    })
}

/// The page of the notice in the interface.
pub fn link(ctx: &Ctx, notice: &RequestNotice) -> String {
    absolute(ctx, notice.link.as_deref().unwrap_or("/requests"))
}

/// The lines of a notice besides its subject: the message, then each extra line.
pub fn text(notice: &RequestNotice) -> String {
    let mut out = notice.message.clone();
    if let Some(comment) = &notice.comment {
        out.push_str(&format!("\n\nComment from {}:\n{}", comment.user.display_name, comment.message));
    }
    for field in &notice.extra {
        out.push_str(&format!("\n{}: {}", field.name, field.value));
    }
    if let Some(pending) = notice.pending_requests.filter(|n| *n > 0) {
        out.push_str(&format!("\nRequests waiting for approval: {pending}"));
    }
    out
}

/// The title of a notice in a message: the event and the subject.
pub fn title(notice: &RequestNotice) -> String {
    notice.subject.clone()
}

/// Whether a Discord id is shaped like one (a snowflake: 17 to 20 digits).
pub fn is_snowflake(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The Discord mentions of the users who want to hear of this notice there.
pub fn discord_mentions(notice: &RequestNotice) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for recipient in notice.recipients.iter().filter(|r| r.wants("discord")) {
        for id in recipient.discord_ids.iter().filter(|id| is_snowflake(id)) {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
    }
    ids
}

/// A Discord message for a notice (upstream Seerr's embed).
pub fn discord_payload(ctx: &Ctx, cfg: &crate::fields::Cfg, notice: &RequestNotice) -> Value {
    let mut fields: Vec<Value> = Vec::new();
    if let Some(comment) = &notice.comment {
        fields.push(json!({
            "name": format!("Comment from {}", comment.user.display_name),
            "value": crate::targets::cut_text(&comment.message, 1024),
            "inline": false,
        }));
    }
    for extra in &notice.extra {
        let value = if extra.name == "Request Status" && notice.event == NotificationType::RequestPending {
            format!("[{}]({})", extra.value, absolute(ctx, "/requests"))
        } else {
            extra.value.clone()
        };
        fields.push(
            json!({ "name": extra.name, "value": crate::targets::cut_text(&value, 1024), "inline": true }),
        );
    }
    let color = match cfg.str("embedColor") {
        "" | "AUTO" => EmbedColor::of(notice.event),
        name => EmbedColor::named(name).unwrap_or_else(|| EmbedColor::of(notice.event)),
    };
    let mut embed = json!({
        "title": crate::targets::cut_text(&format!("{}: {}", notice.event.label(), notice.subject), 256),
        "description": crate::targets::cut_text(&notice.message, 4096),
        "color": color.value(),
        "timestamp": mediarr_db::now().to_rfc3339(),
        "fields": fields,
        "url": link(ctx, notice),
    });
    if cfg.flag("embedPoster")
        && let Some(url) = image(ctx, notice)
    {
        embed["thumbnail"] = json!({ "url": url });
    }
    let mut mentions: Vec<String> = Vec::new();
    let mut users: Vec<String> = Vec::new();
    let mut roles: Vec<String> = Vec::new();
    if cfg.flag("enableMentions") {
        for id in discord_mentions(notice) {
            mentions.push(format!("<@{id}>"));
            users.push(id);
        }
    }
    let role = cfg.text("webhookRoleId");
    let for_managers = notice.recipients.iter().any(|r| r.role == RecipientRole::Manager)
        || matches!(notice.event, NotificationType::RequestPending | NotificationType::IssueCreated);
    if is_snowflake(&role) && for_managers {
        mentions.push(format!("<@&{role}>"));
        roles.push(role);
    }
    let username = if cfg.text("username").is_empty() { ctx.app_title() } else { cfg.text("username") };
    let mut payload = json!({
        "username": username,
        "embeds": [embed],
        "tts": false,
        "content": mentions.join(" "),
        "allowed_mentions": { "users": users, "roles": roles },
    });
    if !cfg.text("avatar").is_empty() {
        payload["avatar_url"] = cfg.text("avatar").into();
    }
    payload
}

/// Text as Slack takes it: `&`, `<` and `>` are its own marks, and `<!channel>` in what a user
/// wrote would call everyone in the channel.
pub fn slack_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// [`slack_escape`]d and cut to `max` characters of what is sent, which is what Slack counts:
/// it refuses the whole message over one text that is too long.
fn slack_block(text: &str, max: usize) -> String {
    let whole = slack_escape(text);
    if whole.chars().count() <= max {
        return whole;
    }
    let mut out = String::new();
    let mut left = max.saturating_sub(1);
    for c in text.chars() {
        let escaped = slack_escape(c.encode_utf8(&mut [0; 4]));
        let Some(rest) = left.checked_sub(escaped.chars().count()) else { break };
        left = rest;
        out.push_str(&escaped);
    }
    out.push('…');
    out
}

/// A Slack message for a notice, in blocks (upstream Seerr's layout).
pub fn slack_payload(ctx: &Ctx, cfg: &crate::fields::Cfg, notice: &RequestNotice) -> Value {
    let mut blocks: Vec<Value> = Vec::new();
    let mut section = json!({
        "type": "section",
        "text": { "type": "mrkdwn", "text": slack_block(&format!("*{}*\n{}", notice.subject, notice.message), 3000) },
    });
    if cfg.flag("embedPoster")
        && let Some(url) = image(ctx, notice)
    {
        let alt = crate::targets::cut_text(&notice.subject, 2000);
        section["accessory"] = json!({ "type": "image", "image_url": url, "alt_text": alt });
    }
    blocks.push(json!({ "type": "header", "text": { "type": "plain_text", "text": notice.event.label() } }));
    blocks.push(section);
    let mut fields: Vec<Value> = notice
        .extra
        .iter()
        .map(
            |f| json!({ "type": "mrkdwn", "text": slack_block(&format!("*{}*\n{}", f.name, f.value), 2000) }),
        )
        .collect();
    if let Some(comment) = &notice.comment {
        let text = format!("*Comment from {}*\n{}", comment.user.display_name, comment.message);
        fields.push(json!({ "type": "mrkdwn", "text": slack_block(&text, 2000) }));
    }
    for chunk in fields.chunks(10) {
        blocks.push(json!({ "type": "section", "fields": chunk }));
    }
    blocks.push(json!({
        "type": "actions",
        "elements": [{
            "action_id": "open-in-app",
            "type": "button",
            "url": link(ctx, notice),
            "text": { "type": "plain_text", "text": format!("View in {}", ctx.app_title()) },
        }],
    }));
    let mut payload = json!({ "text": slack_escape(&notice.subject), "blocks": blocks });
    if !cfg.text("username").is_empty() {
        payload["username"] = cfg.text("username").into();
    }
    if !cfg.text("icon").is_empty() {
        let icon = cfg.text("icon");
        if icon.starts_with(':') {
            payload["icon_emoji"] = icon.into()
        } else {
            payload["icon_url"] = icon.into()
        }
    }
    if !cfg.text("channel").is_empty() {
        payload["channel"] = cfg.text("channel").into();
    }
    payload
}

// ---- webhooks: upstream Seerr's JSON template ----

/// Upstream Seerr's template of the JSON a webhook is sent.
pub const DEFAULT_WEBHOOK_TEMPLATE: &str = r#"{
  "notification_type": "{{notification_type}}",
  "event": "{{event}}",
  "subject": "{{subject}}",
  "message": "{{message}}",
  "image": "{{image}}",
  "{{media}}": {
    "media_type": "{{media_type}}",
    "tmdbId": "{{media_tmdbid}}",
    "tvdbId": "{{media_tvdbid}}",
    "status": "{{media_status}}",
    "status4k": "{{media_status4k}}"
  },
  "{{request}}": {
    "request_id": "{{request_id}}",
    "requestedBy_email": "{{requestedBy_email}}",
    "requestedBy_username": "{{requestedBy_username}}",
    "requestedBy_avatar": "{{requestedBy_avatar}}",
    "requestedBy_settings_discordId": "{{requestedBy_settings_discordId}}",
    "requestedBy_settings_telegramChatId": "{{requestedBy_settings_telegramChatId}}"
  },
  "{{issue}}": {
    "issue_id": "{{issue_id}}",
    "issue_type": "{{issue_type}}",
    "issue_status": "{{issue_status}}",
    "reportedBy_email": "{{reportedBy_email}}",
    "reportedBy_username": "{{reportedBy_username}}",
    "reportedBy_avatar": "{{reportedBy_avatar}}",
    "reportedBy_settings_discordId": "{{reportedBy_settings_discordId}}",
    "reportedBy_settings_telegramChatId": "{{reportedBy_settings_telegramChatId}}"
  },
  "{{comment}}": {
    "comment_message": "{{comment_message}}",
    "commentedBy_email": "{{commentedBy_email}}",
    "commentedBy_username": "{{commentedBy_username}}",
    "commentedBy_avatar": "{{commentedBy_avatar}}",
    "commentedBy_settings_discordId": "{{commentedBy_settings_discordId}}",
    "commentedBy_settings_telegramChatId": "{{commentedBy_settings_telegramChatId}}"
  },
  "{{extra}}": []
}"#;

/// Every variable of the template, for the help of the form.
pub const WEBHOOK_VARIABLES: &[&str] = &[
    "notification_type",
    "event",
    "subject",
    "message",
    "image",
    "notifyuser_username",
    "notifyuser_email",
    "notifyuser_avatar",
    "notifyuser_settings_discordId",
    "notifyuser_settings_telegramChatId",
    "media_type",
    "media_tmdbid",
    "media_tvdbid",
    "media_imdbid",
    "media_status",
    "media_status4k",
    "media_plexRatingKey",
    "media_plexRatingKey4k",
    "media_jellyfinMediaId",
    "request_id",
    "requestedBy_jellyfinUserId",
    "requestedBy_username",
    "requestedBy_email",
    "requestedBy_avatar",
    "requestedBy_settings_discordId",
    "requestedBy_settings_telegramChatId",
    "issue_id",
    "issue_type",
    "issue_status",
    "reportedBy_username",
    "reportedBy_email",
    "reportedBy_avatar",
    "reportedBy_settings_discordId",
    "reportedBy_settings_telegramChatId",
    "comment_message",
    "commentedBy_username",
    "commentedBy_email",
    "commentedBy_avatar",
    "commentedBy_settings_discordId",
    "commentedBy_settings_telegramChatId",
];

fn upper_status(status: &str) -> String {
    let mut out = String::new();
    for c in status.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// The value of a template variable for a notice.
pub fn variable(ctx: &Ctx, notice: &RequestNotice, name: &str) -> String {
    let person = |user: Option<&NoticeUser>| user.cloned().unwrap_or_default();
    // `_discordIds` stands for every id of the user, `_discordId` for the first.
    let discord = |user: &NoticeUser| {
        let ids = &user.discord_ids;
        if name.ends_with("_discordIds") { ids.join(",") } else { ids.first().cloned().unwrap_or_default() }
    };
    let telegram = |user: &NoticeUser| user.telegram_chat_id.clone().unwrap_or_default();
    let notify = person(notice.recipients.iter().find(|r| r.role == RecipientRole::User).map(|r| &r.user));
    let requested = person(notice.request.as_ref().map(|r| &r.requested_by));
    let reporter = person(notice.issue.as_ref().map(|i| &i.reported_by));
    let commenter = person(notice.comment.as_ref().map(|c| &c.user));
    let media = notice.media.clone().unwrap_or_default();
    // The pictures accounts come with are whole addresses. A bare path is one an import
    // brought from another server, which a receiver would not find here.
    let avatar = |user: &NoticeUser| {
        let whole = |a: &&str| a.starts_with("http://") || a.starts_with("https://");
        user.avatar.as_deref().filter(whole).unwrap_or_default().to_string()
    };
    match name {
        "notification_type" => notice.event.upstream_name().into(),
        "event" => notice.event.label().into(),
        "subject" => notice.subject.clone(),
        "message" => notice.message.clone(),
        "image" => image(ctx, notice).unwrap_or_default(),
        "notifyuser_username" => notify.display_name.clone(),
        "notifyuser_email" => notify.email.clone().unwrap_or_default(),
        "notifyuser_avatar" => avatar(&notify),
        "notifyuser_settings_discordId" | "notifyuser_settings_discordIds" => discord(&notify),
        "notifyuser_settings_telegramChatId" => telegram(&notify),
        "media_type" => {
            if media.media_type == "series" {
                "tv".into()
            } else {
                media.media_type.clone()
            }
        }
        "media_tmdbid" => media.tmdb_id.map(|i| i.to_string()).unwrap_or_default(),
        "media_tvdbid" => media.tvdb_id.map(|i| i.to_string()).unwrap_or_default(),
        "media_imdbid" => media.imdb_id.clone().unwrap_or_default(),
        "media_status" => {
            if notice.media.is_some() {
                upper_status(&media.status)
            } else {
                String::new()
            }
        }
        "media_status4k" => {
            if notice.media.is_some() {
                upper_status(&media.status_4k)
            } else {
                String::new()
            }
        }
        "media_plexRatingKey" => media.plex_rating_key.clone().unwrap_or_default(),
        "media_plexRatingKey4k" => media.plex_rating_key_4k.clone().unwrap_or_default(),
        "media_jellyfinMediaId" => media.jellyfin_media_id.clone().unwrap_or_default(),
        "request_id" => notice.request.as_ref().map(|r| r.id.to_string()).unwrap_or_default(),
        "requestedBy_jellyfinUserId" => requested.media_server_user_id.clone().unwrap_or_default(),
        "requestedBy_username" => requested.display_name.clone(),
        "requestedBy_email" => requested.email.clone().unwrap_or_default(),
        "requestedBy_avatar" => avatar(&requested),
        "requestedBy_settings_discordId" | "requestedBy_settings_discordIds" => discord(&requested),
        "requestedBy_settings_telegramChatId" => telegram(&requested),
        "issue_id" => notice.issue.as_ref().map(|i| i.id.to_string()).unwrap_or_default(),
        "issue_type" => notice.issue.as_ref().map(|i| i.kind.to_uppercase()).unwrap_or_default(),
        "issue_status" => notice.issue.as_ref().map(|i| i.status.to_uppercase()).unwrap_or_default(),
        "reportedBy_username" => reporter.display_name.clone(),
        "reportedBy_email" => reporter.email.clone().unwrap_or_default(),
        "reportedBy_avatar" => avatar(&reporter),
        "reportedBy_settings_discordId" | "reportedBy_settings_discordIds" => discord(&reporter),
        "reportedBy_settings_telegramChatId" => telegram(&reporter),
        "comment_message" => notice.comment.as_ref().map(|c| c.message.clone()).unwrap_or_default(),
        "commentedBy_username" => commenter.display_name.clone(),
        "commentedBy_email" => commenter.email.clone().unwrap_or_default(),
        "commentedBy_avatar" => avatar(&commenter),
        "commentedBy_settings_discordId" | "commentedBy_settings_discordIds" => discord(&commenter),
        "commentedBy_settings_telegramChatId" => telegram(&commenter),
        _ => String::new(),
    }
}

/// `text` with every `{{variable}}` put in; `encode` makes each value fit in a URL.
pub fn fill_variables(ctx: &Ctx, notice: &RequestNotice, text: &str, encode: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = after[..end].trim();
        if WEBHOOK_VARIABLES.contains(&name) || name.ends_with("_discordIds") {
            let value = variable(ctx, notice, name);
            if encode {
                // A plus sign stands for a space in a query only, and `%20` everywhere.
                let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
                out.push_str(&encoded.replace('+', "%20"));
            } else {
                out.push_str(&value);
            }
        } else {
            out.push_str(&rest[start..start + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn fill_value(ctx: &Ctx, notice: &RequestNotice, value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(fill_variables(ctx, notice, &s, false)),
        Value::Array(items) => Value::Array(items.into_iter().map(|v| fill_value(ctx, notice, v)).collect()),
        Value::Object(map) => Value::Object(fill_object(ctx, notice, map)),
        other => other,
    }
}

fn fill_object(ctx: &Ctx, notice: &RequestNotice, map: Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in map {
        match key.as_str() {
            "{{extra}}" => {
                out.insert(
                    "extra".into(),
                    serde_json::to_value(&notice.extra).unwrap_or(Value::Array(vec![])),
                );
            }
            "{{media}}" | "{{request}}" | "{{issue}}" | "{{comment}}" => {
                let name = key.trim_matches(|c| c == '{' || c == '}').to_string();
                let present = match name.as_str() {
                    "media" => notice.media.is_some(),
                    "request" => notice.request.is_some(),
                    "issue" => notice.issue.is_some(),
                    _ => notice.comment.is_some(),
                };
                out.insert(name, if present { fill_value(ctx, notice, value) } else { Value::Null });
            }
            _ => {
                out.insert(key, fill_value(ctx, notice, value));
            }
        }
    }
    out
}

/// The JSON a webhook is sent for a notice: the template with every variable put in.
pub fn webhook_payload(ctx: &Ctx, template: &str, notice: &RequestNotice) -> crate::Result<Value> {
    let template = if template.trim().is_empty() { DEFAULT_WEBHOOK_TEMPLATE } else { template };
    let parsed: Value = serde_json::from_str(template)
        .map_err(|e| crate::Error::invalid(format!("the JSON template is not JSON: {e}")))?;
    Ok(fill_value(ctx, notice, parsed))
}

/// Checks a webhook template.
pub fn check_template(template: &str) -> Option<String> {
    if template.trim().is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(template) {
        Ok(Value::Object(_)) => None,
        Ok(_) => Some("The JSON template is an object, in braces".into()),
        Err(e) => Some(format!("The JSON template is not JSON: {e}")),
    }
}

// ---- email ----

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// An email for a notice: its subject, its text and its HTML (upstream Seerr's templates:
/// one for requests, one for issues and their comments, one for the test).
pub fn email(
    ctx: &Ctx,
    cfg: &crate::fields::Cfg,
    notice: &RequestNotice,
    to: Option<&NoticeRecipient>,
) -> (String, String, String) {
    let app = ctx.app_title();
    let subject = format!("{} - {}", notice.subject, app);
    let greeting = to.map(|r| format!("Hi, {}.", r.user.display_name)).unwrap_or_else(|| "Hello.".into());
    let url = link(ctx, notice);
    let mut text = format!("{greeting}\n\n{}\n\n{}\n", notice.event.label(), self::text(notice));
    text.push_str(&format!("\nOpen in {app}: {url}\n"));
    let mut rows = String::new();
    for field in &notice.extra {
        rows.push_str(&format!(
            "<tr><td style=\"padding:4px 12px 4px 0;color:#9ca3af;white-space:nowrap\">{}</td><td style=\"padding:4px 0;color:#f3f4f6\">{}</td></tr>",
            escape(&field.name),
            escape(&field.value)
        ));
    }
    let comment = notice
        .comment
        .as_ref()
        .map(|c| {
            format!(
                "<p style=\"margin:16px 0 4px;color:#9ca3af\">Comment from {}</p><blockquote style=\"margin:0;padding:8px 12px;border-left:3px solid #6366f1;color:#e5e7eb\">{}</blockquote>",
                escape(&c.user.display_name),
                escape(&c.message).replace('\n', "<br>")
            )
        })
        .unwrap_or_default();
    let poster = if cfg.flag("embedPoster") {
        image(ctx, notice)
            .map(|src| {
                format!(
                    "<td style=\"width:120px;vertical-align:top;padding-left:16px\"><img src=\"{}\" alt=\"\" width=\"120\" style=\"border-radius:8px;display:block\"></td>",
                    escape(&src)
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let logo = if cfg.flag("usePublicLogo") {
        format!(
            "<img src=\"{}\" alt=\"{}\" height=\"32\" style=\"display:block;margin-bottom:16px\">",
            escape(&absolute(ctx, "/logo.svg")),
            escape(&app)
        )
    } else {
        format!(
            "<p style=\"margin:0 0 16px;font-size:20px;font-weight:700;color:#f9fafb\">{}</p>",
            escape(&app)
        )
    };
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{title}</title></head>\
<body style=\"margin:0;padding:24px;background:#111827;font-family:Helvetica,Arial,sans-serif\">\
<table role=\"presentation\" width=\"100%\" style=\"max-width:600px;margin:0 auto;background:#1f2937;border-radius:12px;padding:24px\"><tr><td>\
{logo}\
<p style=\"margin:0 0 8px;color:#d1d5db\">{greeting}</p>\
<p style=\"margin:0 0 4px;color:#a5b4fc;font-size:13px;text-transform:uppercase;letter-spacing:.05em\">{event}</p>\
<table role=\"presentation\" width=\"100%\"><tr><td style=\"vertical-align:top\">\
<h1 style=\"margin:0 0 12px;font-size:22px;color:#f9fafb\">{subject}</h1>\
<p style=\"margin:0 0 16px;color:#e5e7eb;line-height:1.5\">{message}</p>\
<table role=\"presentation\">{rows}</table>{comment}\
</td>{poster}</tr></table>\
<p style=\"margin:24px 0 0\"><a href=\"{url}\" style=\"display:inline-block;padding:10px 18px;background:#6366f1;color:#fff;border-radius:8px;text-decoration:none\">Open in {app_html}</a></p>\
</td></tr></table></body></html>",
        title = escape(&subject),
        logo = logo,
        greeting = escape(&greeting),
        event = escape(notice.event.label()),
        subject = escape(&notice.subject),
        message = escape(&notice.message).replace('\n', "<br>"),
        rows = rows,
        comment = comment,
        poster = poster,
        url = escape(&url),
        app_html = escape(&app),
    );
    (subject, text, html)
}

// ---- reaching each user ----

/// The settings `kind` is sent to one user with, made from the notification's own; `None`
/// when the kind does not reach people one by one, or the user cannot be reached by it.
pub fn personal_settings(kind: &str, settings: &Value, recipient: &NoticeRecipient) -> Option<Value> {
    let agent = agent_of(kind)?;
    if !recipient.wants(agent) {
        return None;
    }
    let mut out = settings.clone();
    let set = |out: &mut Value, key: &str, value: Value| {
        if let Some(map) = out.as_object_mut() {
            map.insert(key.into(), value);
        }
    };
    match agent {
        "email" => {
            let address = recipient.email.clone()?;
            let pgp_key = recipient.pgp_key.clone().unwrap_or_default();
            // Someone among the notification's own addresses has the notice already; only
            // mail encrypted to their key is another one.
            let lists: &[&str] = if kind == "Email" { &["to", "cc", "bcc"] } else { &["recipients"] };
            let own = crate::fields::Cfg(settings.clone());
            if pgp_key.is_empty()
                && lists
                    .iter()
                    .any(|key| own.list(key).iter().any(|a| a.trim().eq_ignore_ascii_case(&address)))
            {
                return None;
            }
            match kind {
                "Email" => {
                    set(&mut out, "to", json!([address]));
                    set(&mut out, "cc", json!([]));
                    set(&mut out, "bcc", json!([]));
                }
                _ => set(&mut out, "recipients", json!([address])),
            }
            set(&mut out, "pgpKey", json!(pgp_key));
        }
        "telegram" => {
            let chat = recipient.telegram_chat_id.clone()?;
            if settings.get("chatId").and_then(Value::as_str) == Some(chat.as_str()) {
                return None;
            }
            set(&mut out, "chatId", json!(chat));
            let topic =
                recipient.telegram_thread_id.as_deref().and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
            set(&mut out, "topicId", json!(topic));
            set(&mut out, "sendSilently", json!(recipient.telegram_silent));
        }
        "pushover" => {
            let key = recipient.pushover_user_key.clone()?;
            if settings.get("userKey").and_then(Value::as_str) == Some(key.as_str()) {
                return None;
            }
            set(&mut out, "userKey", json!(key));
            set(&mut out, "devices", json!([]));
            if let Some(token) = &recipient.pushover_application_token {
                set(&mut out, "apiKey", json!(token));
            }
            if let Some(sound) = &recipient.pushover_sound {
                set(&mut out, "sound", json!(sound));
            }
        }
        "pushbullet" => {
            let token = recipient.pushbullet_access_token.clone()?;
            if settings.get("apiKey").and_then(Value::as_str) == Some(token.as_str()) {
                return None;
            }
            set(&mut out, "apiKey", json!(token));
            set(&mut out, "deviceIds", json!([]));
            set(&mut out, "channelTags", json!([]));
        }
        _ => return None,
    }
    Some(out)
}

/// A notice as it is sent to one user: only that user is named among the recipients.
pub fn for_one(notice: &RequestNotice, recipient: &NoticeRecipient) -> RequestNotice {
    RequestNotice { recipients: vec![recipient.clone()], ..notice.clone() }
}
