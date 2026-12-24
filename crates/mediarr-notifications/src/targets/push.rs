//! The targets that take a title and a line of text: Apprise, Gotify, Join, Ntfy, Prowl,
//! Pushcut, Pushover, Pushsafer, Signal, Simplepush and Telegram.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mediarr_core::announce::Announcement;
use mediarr_http::Request;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field};
use crate::message::{Note, describe, links, poster};
use crate::model::{COMMON, Ctx, Kind, Target};
use crate::net::{self, built};
use crate::targets::cut_text;
use crate::usage::NotificationUse;

type Problems = Vec<(String, String)>;

fn problem(list: &mut Problems, key: &str, message: &str) {
    list.push((key.to_string(), message.to_string()));
}

/// The pages a media type can link to, as the choices of a select.
fn link_options(ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
    let mut options: Vec<(&'static str, &'static str)> = Vec::new();
    for (_, usage) in ctx.uses.iter() {
        for link in usage.links {
            if !options.iter().any(|(id, _)| *id == link.id) {
                options.push((link.id, link.label));
            }
        }
    }
    options
}

fn first_link(ctx: &Ctx) -> &'static str {
    link_options(ctx).first().map(|(id, _)| *id).unwrap_or("")
}

fn usage_and_note(ctx: &Ctx, announcement: &Announcement) -> (NotificationUse, Note) {
    let usage = ctx.usage_of(announcement);
    let note = describe(announcement, &usage, &ctx.app);
    (usage, note)
}

// ----- Apprise ------------------------------------------------------------------------------

pub const APPRISE: Kind = Kind {
    id: "Apprise",
    name: "Apprise",
    link: "https://github.com/caronc/apprise",
    message: None,
    supports: COMMON,
    fields: apprise_fields,
    validate: apprise_validate,
    build: |settings| Ok(Box::new(Apprise(Cfg(settings.clone())))),
};

fn apprise_fields(_: &Ctx) -> Vec<Field> {
    vec![
        Field::select(
            "mode",
            "Deliver Through",
            "An Apprise API server you run, or the apprise program installed on this machine",
            &[("api", "Apprise API server"), ("cli", "Local apprise program")],
            "api",
        ),
        Field::url("serverUrl", "Apprise Server URL", "Apprise server URL, including http(s):// and port if needed")
            .placeholder("http://localhost:8000")
            .link("https://github.com/caronc/apprise-api"),
        Field::text(
            "configurationKey",
            "Apprise Configuration Key",
            "Configuration Key for the Persistent Storage Solution. Leave empty if Stateless URLs is used.",
        )
        .link("https://github.com/caronc/apprise-api#persistent-storage-solution"),
        Field::text(
            "statelessUrls",
            "Apprise Stateless URLs",
            "One or more service URLs separated by commas or spaces, such as discord://webhook_id/webhook_token. Every service and its URL scheme is listed below the form. Leave empty if Persistent Storage is used.",
        )
        .secret()
        .link("https://github.com/caronc/apprise#productivity-based-notifications"),
        Field::path(
            "programPath",
            "Apprise Program",
            "With the local program: its path, or apprise to find it on the PATH",
        )
        .default_value("apprise")
        .advanced(),
        Field::select(
            "notificationType",
            "Apprise Notification Type",
            "",
            &[("info", "Info"), ("success", "Success"), ("warning", "Warning"), ("failure", "Failure")],
            "info",
        ),
        Field::text_list("tags", "Apprise Tags", "Optionally notify only those tagged accordingly."),
        Field::checkbox("includePoster", "Include Poster", "Include poster in message", false),
        Field::text("authUsername", "Username", "HTTP Basic Auth Username"),
        Field::password("authPassword", "Password", "HTTP Basic Auth Password"),
    ]
}

/// The service URLs of a list separated by commas, spaces or lines.
fn apprise_urls(text: &str) -> Vec<String> {
    crate::fields::addresses(text).map(str::to_string).collect()
}

/// What is wrong with one service URL, if anything: a scheme Apprise does not know, or a host
/// Mediarr never contacts.
fn apprise_url_problem(url: &str) -> Option<String> {
    let Some(service) = crate::apprise::service_of(url) else {
        let scheme = url.split_once("://").map(|(s, _)| s).unwrap_or(url);
        return Some(format!("{scheme}:// is not the URL scheme of any service Apprise delivers to"));
    };
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or_default();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    if let Some(domain) = mediarr_http::policy::servarr_domain(host) {
        return Some(format!("{} URL names {domain}, which Mediarr never contacts", service.name));
    }
    None
}

fn apprise_validate(settings: &Value) -> Problems {
    let c = Cfg(settings.clone());
    let mut out = Vec::new();
    let (key, urls) = (c.text("configurationKey"), c.text("statelessUrls"));
    if c.str("mode") == "cli" {
        if urls.is_empty() {
            problem(&mut out, "statelessUrls", "The local apprise program needs the service URLs");
        }
        if !key.is_empty() {
            problem(&mut out, "configurationKey", "A configuration key is kept by an Apprise API server");
        }
        if c.text("programPath").is_empty() {
            problem(&mut out, "programPath", "Name the apprise program");
        }
    } else {
        if c.text("serverUrl").is_empty() {
            problem(&mut out, "serverUrl", "An Apprise API server needs its URL");
        }
        let either = "Use either Configuration Key or Stateless URLs";
        if key.is_empty() && urls.is_empty() {
            problem(&mut out, "configurationKey", either);
            problem(&mut out, "statelessUrls", either);
        }
        if !key.is_empty() && !urls.is_empty() {
            problem(&mut out, "statelessUrls", either);
        }
    }
    if !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        problem(&mut out, "configurationKey", "Allowed characters a-z, 0-9 and -");
    }
    if !urls.is_empty() && !c.list("tags").is_empty() {
        problem(&mut out, "tags", "Stateless URLs do not support tags");
    }
    if let Some(message) = apprise_urls(&urls).iter().find_map(|u| apprise_url_problem(u)) {
        problem(&mut out, "statelessUrls", &message);
    }
    out
}

struct Apprise(Cfg);

impl Apprise {
    async fn push(&self, ctx: &Ctx, title: &str, body: &str, poster: Option<&str>) -> Result<()> {
        if self.0.str("mode") == "cli" {
            return self.run(ctx, title, body, poster).await;
        }
        let c = &self.0;
        let base = c.text("serverUrl");
        let base = base.trim_end_matches(['/', ' ']);
        let key = c.text("configurationKey");
        let mut payload = json!({ "title": title, "body": body, "type": c.str("notificationType") });
        let url = if key.is_empty() {
            payload["urls"] = c.text("statelessUrls").into();
            format!("{base}/notify")
        } else {
            format!("{base}/notify/{}", url_segment(&key))
        };
        let tags = c.list("tags");
        if !tags.is_empty() {
            payload["tag"] = tags.join(",").into();
        }
        if c.flag("includePoster")
            && let Some(poster) = poster
        {
            payload["attachment"] = poster.into();
        }
        let mut request = built(Request::post(&url))?.json(&payload).map_err(Error::from)?;
        if !c.str("authUsername").is_empty() || !c.str("authPassword").is_empty() {
            request = built(
                request.header("Authorization", &net::basic(c.str("authUsername"), c.str("authPassword"))),
            )?;
        }
        net::send(ctx, "Apprise", request).await?;
        Ok(())
    }

    /// Hands the message to the apprise program on this machine, which delivers it to every
    /// service URL itself. Refused in safe mode, like every program.
    async fn run(&self, ctx: &Ctx, title: &str, body: &str, poster: Option<&str>) -> Result<()> {
        let c = &self.0;
        let urls = apprise_urls(&c.text("statelessUrls"));
        if urls.is_empty() {
            return Err(Error::invalid("the local apprise program needs the service URLs"));
        }
        if let Some(message) = urls.iter().find_map(|u| apprise_url_problem(u)) {
            return Err(Error::invalid(message));
        }
        let mut program = mediarr_fs::Program::new()
            .arg("--title")
            .arg(title)
            .arg("--body")
            .arg(body)
            .arg("--notification-type")
            .arg(c.str("notificationType"))
            .timeout(std::time::Duration::from_secs(60));
        if c.flag("includePoster")
            && let Some(poster) = poster
        {
            program = program.arg("--attach").arg(poster);
        }
        program = program.arg("--").args(urls);
        let path = c.text("programPath");
        let output = ctx.fs.run_program(std::path::Path::new(&path), program).await?;
        if output.success() {
            return Ok(());
        }
        let said = if output.stderr.is_empty() { output.stdout_text() } else { output.stderr_text() };
        let said: String = said.trim().chars().take(300).collect();
        Err(Error::service(
            "apprise",
            if said.is_empty() { "it did not deliver the message".into() } else { said },
        ))
    }
}

fn url_segment(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20")
}

#[async_trait::async_trait]
impl Target for Apprise {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        let body = match &announcement.body {
            mediarr_core::announce::Body::TitleAdded { title } => {
                format!(
                    "{} ({}) added to library",
                    title.name,
                    title.year.map(|y| y.to_string()).unwrap_or_default()
                )
            }
            _ => note.body.clone(),
        };
        self.push(ctx, &note.title, &body, announcement.title().and_then(poster)).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            &format!("{} - Test Notification", ctx.app.name),
            "Success! You have properly configured your apprise notification settings.",
            None,
        )
        .await
    }
}

// ----- Gotify -------------------------------------------------------------------------------

pub const GOTIFY: Kind = Kind {
    id: "Gotify",
    name: "Gotify",
    link: "https://gotify.net/",
    message: None,
    supports: COMMON,
    fields: gotify_fields,
    validate: gotify_validate,
    build: |settings| Ok(Box::new(Gotify(Cfg(settings.clone())))),
};

fn gotify_fields(ctx: &Ctx) -> Vec<Field> {
    let noun = ctx.nouns();
    let options = link_options(ctx);
    vec![
        Field::url("server", "Gotify Server", "Gotify server URL, including http(s):// and port if needed")
            .required(),
        Field::password("appToken", "App Token", "The Application Token generated by Gotify").required(),
        Field::select(
            "priority",
            "Priority",
            "Priority of the notification",
            &[("0", "Min"), ("2", "Low"), ("5", "Normal"), ("8", "High")],
            "5",
        ),
        Field::checkbox(
            "includePoster",
            &format!("Include {} Poster", capitalised(&noun)),
            &format!("Include {noun} poster in message"),
            false,
        ),
        Field::multi_select(
            "metadataLinks",
            "Metadata Links",
            &format!("Add a links to {noun} metadata when sending notifications"),
            &options,
            &[],
        ),
        Field::select(
            "preferredMetadataLink",
            "Preferred Metadata Link",
            "Metadata link for clients that only support a single link",
            &options,
            first_link(ctx),
        ),
    ]
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn gotify_validate(settings: &Value) -> Problems {
    let c = Cfg(settings.clone());
    let mut out = Vec::new();
    let links = c.list("metadataLinks");
    if !links.is_empty() && !links.iter().any(|l| l == c.str("preferredMetadataLink")) {
        problem(&mut out, "preferredMetadataLink", "Must be a selected link");
    }
    out
}

struct Gotify(Cfg);

impl Gotify {
    async fn push(
        &self,
        ctx: &Ctx,
        announcement: Option<&Announcement>,
        title: &str,
        text: &str,
    ) -> Result<()> {
        let c = &self.0;
        let mut markdown = false;
        let mut message = format!("{text}\n");
        let mut extras = serde_json::Map::new();
        let mut notification = serde_json::Map::new();
        let title_info = announcement.and_then(Announcement::title);
        if let Some(info) = title_info {
            let usage = ctx.usage(Some(&info.media_type));
            if c.flag("includePoster")
                && let Some(poster) = poster(info)
            {
                markdown = true;
                message.push_str(&format!("\r![]({poster})\n"));
                notification.insert("bigImageUrl".into(), poster.into());
            }
            let chosen = c.list("metadataLinks");
            if !chosen.is_empty() {
                markdown = true;
                message.push('\n');
                for template in usage.links.iter().filter(|t| chosen.iter().any(|c| c == t.id)) {
                    let Some(id) =
                        info.links.get(template.source).filter(|id| !id.is_empty() && id.as_str() != "0")
                    else {
                        continue;
                    };
                    let url = template.url.replace("{}", id);
                    message.push_str(&format!("[{}]({url})\n", template.label));
                    if template.id == c.str("preferredMetadataLink") {
                        notification.insert("click".into(), json!({ "url": url }));
                    }
                }
            }
        }
        if !notification.is_empty() {
            extras.insert("client::notification".into(), Value::Object(notification));
        }
        extras.insert(
            "client::display".into(),
            json!({ "contentType": if markdown { "text/markdown" } else { "text/plain" } }),
        );
        let payload = json!({
            "title": title,
            "message": message,
            "priority": c.str("priority").parse::<i64>().unwrap_or(5),
            "extras": extras,
        });
        let base = c.text("server");
        let url = format!("{}/message", base.trim_end_matches('/'));
        let request = built(Request::post(&url))?
            .query(&[("token", c.str("appToken"))])
            .json(&payload)
            .map_err(Error::from)?;
        net::send(ctx, "Gotify", request).await.map(drop).map_err(|e| match e {
            Error::Authentication { .. } => {
                Error::Authentication { service: "Gotify".into(), message: "AuthToken is invalid".into() }
            }
            other => other,
        })
    }
}

#[async_trait::async_trait]
impl Target for Gotify {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, Some(announcement), &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, None, "Test Notification", &format!("This is a test message from {}", ctx.app.name))
            .await
    }
}

// ----- Join ---------------------------------------------------------------------------------

pub const JOIN: Kind = Kind {
    id: "Join",
    name: "Join",
    link: "https://joaoapps.com/join/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "The API Key from your Join account settings (click Join API button).")
                .required()
                .link("https://joinjoaomgcd.appspot.com/"),
            Field::text(
                "deviceIds",
                "Device IDs",
                "Deprecated, use Device Names instead. Comma separated list of Device IDs you'd like to send notifications to. If unset, all devices will receive notifications.",
            )
            .advanced(),
            Field::text(
                "deviceNames",
                "Device Names",
                "Comma separated list of full or partial device names you'd like to send notifications to. If unset, all devices will receive notifications.",
            )
            .link("https://joaoapps.com/join/api/"),
            Field::select(
                "priority",
                "Notification Priority",
                "",
                &[("-2", "Silent"), ("-1", "Quiet"), ("0", "Normal"), ("1", "High"), ("2", "Emergency")],
                "0",
            ),
        ]
    },
    validate: |settings| {
        let mut out = Vec::new();
        if !Cfg(settings.clone()).text("deviceIds").is_empty() {
            problem(&mut out, "deviceIds", "Use Device Names instead");
        }
        out
    },
    build: |settings| Ok(Box::new(Join(Cfg(settings.clone())))),
};

struct Join(Cfg);

impl Join {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let mut query: Vec<(&str, String)> = Vec::new();
        if !c.text("deviceNames").is_empty() {
            query.push(("deviceNames", c.text("deviceNames")));
        } else if !c.text("deviceIds").is_empty() {
            query.push(("deviceIds", c.text("deviceIds")));
        } else {
            query.push(("deviceId", "group.all".into()));
        }
        query.push(("apikey", c.str("apiKey").to_string()));
        query.push(("title", title.to_string()));
        query.push(("text", text.to_string()));
        query.push(("priority", c.str("priority").to_string()));
        let request = built(Request::get("https://joinjoaomgcd.appspot.com/_ah/api/messaging/v1/sendPush"))?
            .query(&query);
        let answer = net::json(ctx, "Join", request).await?;
        if answer["success"].as_bool() == Some(true) {
            return Ok(());
        }
        if answer["userAuthError"].as_bool() == Some(true) {
            return Err(Error::Authentication {
                service: "Join".into(),
                message: "Authentication failed.".into(),
            });
        }
        match answer["errorMessage"].as_str() {
            Some("No device to send message to") => Err(Error::Authentication {
                service: "Join".into(),
                message: "Authentication failed.".into(),
            }),
            Some("No devices to send to") => Err(Error::invalid("Join: Device IDs appear invalid.")),
            Some(message) => Err(Error::service("Join", message)),
            None => Err(Error::service("Join", "Unknown error. Join message failed to send.")),
        }
    }
}

#[async_trait::async_trait]
impl Target for Join {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.branded, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}.", ctx.app.name)).await
    }
}

// ----- Ntfy ---------------------------------------------------------------------------------

const NTFY_INVALID_TOPICS: [&str; 8] =
    ["announcements", "app", "docs", "settings", "stats", "mytopic-rw", "mytopic-ro", "mytopic-wo"];

pub const NTFY: Kind = Kind {
    id: "Ntfy",
    name: "ntfy.sh",
    link: "https://ntfy.sh/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::url("serverUrl", "Server URL", "Leave blank to use public server (https://ntfy.sh)")
                .placeholder("https://ntfy.sh")
                .link("https://ntfy.sh/docs/install/"),
            Field::password(
                "accessToken",
                "Access Token",
                "Optional token-based authorization. Takes priority over username/password",
            )
            .link("https://docs.ntfy.sh/config/#access-tokens"),
            Field::text("userName", "Username", "Optional username"),
            Field::password("password", "Password", "Optional password"),
            Field::select(
                "priority",
                "Priority",
                "",
                &[("1", "Min"), ("2", "Low"), ("3", "Default"), ("4", "High"), ("5", "Max")],
                "3",
            ),
            Field::text_list("topics", "Topics", "List of Topics to send notifications to")
                .required()
                .placeholder("Topic1234,Topic4321"),
            Field::text_list("tags", "Ntfy Tags and Emojis", "Optional list of tags or emojis to use")
                .placeholder("warning,skull")
                .link("https://ntfy.sh/docs/emojis/"),
            Field::url("clickUrl", "Click Url", "Optional link when user clicks notification"),
            Field::key_values("headers", "Headers", "").advanced().secret(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        for topic in c.list("topics") {
            let fine = !topic.is_empty()
                && topic.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
                && !NTFY_INVALID_TOPICS.contains(&topic.as_str());
            if !fine {
                problem(&mut out, "topics", "Invalid topic");
            }
        }
        if c.str("accessToken").is_empty() {
            if !c.str("userName").is_empty() && c.str("password").is_empty() {
                problem(&mut out, "password", "must not be empty");
            }
            if !c.str("password").is_empty() && c.str("userName").is_empty() {
                problem(&mut out, "userName", "must not be empty");
            }
        }
        out
    },
    build: |settings| Ok(Box::new(Ntfy(Cfg(settings.clone())))),
};

struct Ntfy(Cfg);

impl Ntfy {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let server =
            if c.text("serverUrl").is_empty() { "https://ntfy.sh".to_string() } else { c.text("serverUrl") };
        let mut failed = None;
        for topic in c.list("topics") {
            let mut query = vec![
                ("title", title.to_string()),
                ("message", text.to_string()),
                ("priority", c.str("priority").to_string()),
            ];
            let tags = c.list("tags");
            if !tags.is_empty() {
                query.push(("tags", tags.join(",")));
            }
            if !c.text("clickUrl").is_empty() {
                query.push(("click", c.text("clickUrl")));
            }
            let mut request =
                built(Request::post(&format!("{}/{topic}", server.trim_end_matches('/'))))?.query(&query);
            if !c.str("accessToken").is_empty() {
                request =
                    built(request.header("Authorization", &format!("Bearer {}", c.str("accessToken"))))?;
            } else if !c.str("userName").is_empty() && !c.str("password").is_empty() {
                request = built(
                    request.header("Authorization", &net::basic(c.str("userName"), c.str("password"))),
                )?;
            }
            for pair in c.pairs("headers") {
                request = built(request.header(&pair.key, &pair.value))?;
            }
            if let Err(error) = net::send(ctx, "ntfy", request).await {
                failed = Some(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

#[async_trait::async_trait]
impl Target for Ntfy {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.branded, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            &format!("{} - Test Notification", ctx.app.name),
            &format!("This is a test message from {}", ctx.app.name),
        )
        .await
    }
}

// ----- Prowl --------------------------------------------------------------------------------

pub const PROWL: Kind = Kind {
    id: "Prowl",
    name: "Prowl",
    link: "https://www.prowlapp.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "")
                .required()
                .link("https://www.prowlapp.com/api_settings.php"),
            Field::select(
                "priority",
                "Priority",
                "",
                &[("-2", "Very Low"), ("-1", "Low"), ("0", "Normal"), ("1", "High"), ("2", "Emergency")],
                "0",
            ),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Prowl(Cfg(settings.clone())))),
};

struct Prowl(Cfg);

impl Prowl {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let request = built(Request::post("https://api.prowlapp.com/publicapi/add"))?
            .form(&[
                ("apikey", c.str("apiKey")),
                ("application", ctx.app.name.as_str()),
                ("event", title),
                ("description", text),
                ("priority", c.str("priority")),
            ])
            .map_err(Error::from)?;
        net::send(ctx, "Prowl", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Prowl {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }
}

// ----- Pushcut ------------------------------------------------------------------------------

pub const PUSHCUT: Kind = Kind {
    id: "Pushcut",
    name: "Pushcut",
    link: "https://www.pushcut.io/",
    message: None,
    supports: COMMON,
    fields: |ctx| {
        vec![
            Field::text(
                "notificationName",
                "Notification Name",
                "Notification name from Notifications tab of the Pushcut app",
            )
            .required(),
            Field::password(
                "apiKey",
                "API Key",
                "API Keys can be managed in the Account view of the Pushcut app",
            )
            .required(),
            Field::checkbox(
                "timeSensitive",
                "Time Sensitive",
                "Enable to mark the notification as \"Time Sensitive\"",
                false,
            ),
            Field::checkbox("includePoster", "Include Poster", "Include poster with notification", false),
            Field::multi_select(
                "metadataLinks",
                "Metadata Links",
                &format!("Add a links to {} metadata when sending notifications", ctx.nouns()),
                &link_options(ctx),
                &[],
            ),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Pushcut(Cfg(settings.clone())))),
};

struct Pushcut(Cfg);

impl Pushcut {
    async fn push(
        &self,
        ctx: &Ctx,
        title: &str,
        text: &str,
        poster: Option<&str>,
        actions: &[(String, String)],
    ) -> Result<()> {
        let c = &self.0;
        let mut payload = json!({
            "title": title,
            "text": text,
            "isTimeSensitive": c.flag("timeSensitive"),
            "actions": actions.iter().map(|(name, url)| json!({ "name": name, "url": url })).collect::<Vec<_>>(),
        });
        if c.flag("includePoster")
            && let Some(poster) = poster
        {
            payload["image"] = poster.into();
        }
        let url =
            format!("https://api.pushcut.io/v1/notifications/{}", url_segment(c.str("notificationName")));
        let request = built(Request::post(&url))?
            .header("API-Key", c.str("apiKey"))
            .and_then(|r| r.header("Accept", "application/json"))
            .and_then(|r| r.json(&payload))
            .map_err(Error::from)?;
        net::send(ctx, "Pushcut", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Pushcut {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        use mediarr_core::announce::AnnouncementKind as K;
        let (usage, note) = usage_and_note(ctx, announcement);
        let title = if matches!(
            note.kind,
            K::HealthIssue
                | K::HealthRestored
                | K::ApplicationUpdate
                | K::ManualInteractionRequired
                | K::Maintenance
        ) {
            &note.branded
        } else {
            &note.title
        };
        let info = announcement.title();
        let actions = info.map(|i| links(i, &usage, &self.0.list("metadataLinks"))).unwrap_or_default();
        self.push(ctx, title, &note.body, info.and_then(poster), &actions).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            &format!("{} Test Title", ctx.app.name),
            "Success! You have properly configured your Pushcut notification settings.",
            None,
            &[],
        )
        .await
    }
}

// ----- Pushover -----------------------------------------------------------------------------

pub const PUSHOVER: Kind = Kind {
    id: "Pushover",
    name: "Pushover",
    link: "https://pushover.net/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "")
                .required()
                .link("https://pushover.net/apps/clone/radarr"),
            Field::password("userKey", "User Key", "").required().link("https://pushover.net/"),
            Field::text_list(
                "devices",
                "Devices",
                "List of device names (leave blank to send to all devices)",
            )
            .placeholder("device1"),
            Field::select(
                "priority",
                "Priority",
                "",
                &[("-2", "Silent"), ("-1", "Quiet"), ("0", "Normal"), ("1", "High"), ("2", "Emergency")],
                "0",
            ),
            Field::number(
                "retry",
                "Retry",
                "Interval to retry Emergency alerts, minimum 30 seconds",
                0..=86400,
                0,
            ),
            Field::number(
                "expire",
                "Expire",
                "Maximum time to retry Emergency alerts, maximum 86400 seconds",
                0..=86400,
                0,
            ),
            Field::number(
                "ttl",
                "Time To Live",
                "Time in seconds before the message expires. Set to 0 for unlimited duration",
                0..=i32::MAX as i64,
                0,
            )
            .advanced(),
            Field::select("sound", "Sound", "Notification sound, leave blank to use the default", &[], "")
                .link("https://pushover.net/api#sounds")
                .options_from("getSounds"),
            crate::targets::services::request_poster_field(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if c.str("priority") == "2" && !(30..=86400).contains(&c.int("retry")) {
            problem(&mut out, "retry", "must be from 30 to 86400 seconds for emergency messages");
        }
        out
    },
    build: |settings| Ok(Box::new(Pushover(Cfg(settings.clone())))),
};

struct Pushover(Cfg);

impl Pushover {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        self.push_with(ctx, title, text, None, None).await
    }

    async fn push_with(
        &self,
        ctx: &Ctx,
        title: &str,
        text: &str,
        url: Option<(String, String)>,
        picture: Option<(String, Vec<u8>)>,
    ) -> Result<()> {
        let c = &self.0;
        let mut form: Vec<(&str, String)> = vec![
            ("token", c.str("apiKey").to_string()),
            ("user", c.str("userKey").to_string()),
            ("device", c.list("devices").join(",")),
            // Pushover refuses a longer title or message.
            ("title", cut_text(title, 250)),
            ("message", cut_text(text, 1024)),
            ("priority", c.str("priority").to_string()),
        ];
        if c.str("priority") == "2" {
            form.push(("retry", c.int("retry").to_string()));
            form.push(("expire", c.int("expire").to_string()));
        }
        if c.int("ttl") > 0 {
            form.push(("ttl", c.int("ttl").to_string()));
        }
        if !c.text("sound").is_empty() {
            form.push(("sound", c.text("sound")));
        }
        if let Some((url, label)) = url {
            form.push(("url", url));
            form.push(("url_title", label));
            form.push(("html", "0".into()));
        }
        if let Some((kind, bytes)) = picture {
            form.push(("attachment_base64", BASE64.encode(bytes)));
            form.push(("attachment_type", kind));
        }
        let request = built(Request::post("https://api.pushover.net/1/messages.json"))?
            .form(&form)
            .map_err(Error::from)?;
        net::send(ctx, "Pushover", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Pushover {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let mediarr_core::announce::Body::Request { notice } = &announcement.body {
            let link = (crate::request::link(ctx, notice), format!("View in {}", ctx.app_title()));
            let title = format!("{} - {}", notice.event.label(), notice.subject);
            let image = crate::request::image(ctx, notice).filter(|_| self.0.flag("embedPoster"));
            let picture = match image {
                Some(image) => net::picture(ctx, &image).await,
                None => None,
            };
            return self.push_with(ctx, &title, &crate::request::text(notice), Some(link), picture).await;
        }
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn action(
        &self,
        ctx: &Ctx,
        name: &str,
        _query: &std::collections::BTreeMap<String, String>,
    ) -> Result<Value> {
        if name != "getSounds" {
            return Err(Error::invalid(format!("there is no action named {name}")));
        }
        if self.0.str("apiKey").is_empty() {
            return Ok(json!({ "options": [] }));
        }
        let request = built(Request::get("https://api.pushover.net/1/sounds.json"))?
            .query(&[("token", self.0.str("apiKey"))]);
        let answer = net::json(ctx, "Pushover", request).await?;
        let mut options: Vec<(String, String)> = answer["sounds"]
            .as_object()
            .map(|sounds| {
                sounds
                    .iter()
                    .map(|(id, name)| (id.clone(), name.as_str().unwrap_or(id).to_string()))
                    .collect()
            })
            .unwrap_or_default();
        options.sort_by_key(|(_, name)| name.to_lowercase());
        options.insert(0, (String::new(), "Device default".into()));
        Ok(
            json!({ "options": options.into_iter().map(|(value, label)| json!({ "value": value, "label": label })).collect::<Vec<_>>() }),
        )
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }
}

// ----- Pushsafer ----------------------------------------------------------------------------

pub const PUSHSAFER: Kind = Kind {
    id: "Pushsafer",
    name: "Pushsafer",
    link: "https://www.pushsafer.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "")
                .required()
                .link("https://www.pushsafer.com/en/pushapi_ext#API-K"),
            Field::text_list(
                "deviceIds",
                "Device IDs",
                "Device Group ID or list of Device IDs (leave blank to send to all devices)",
            )
            .placeholder("123456789|987654321"),
            Field::select(
                "priority",
                "Priority",
                "",
                &[("-2", "Silent"), ("-1", "Quiet"), ("0", "Normal"), ("1", "High"), ("2", "Emergency")],
                "0",
            ),
            Field::number(
                "retry",
                "Retry",
                "Interval to retry Emergency alerts, minimum 60 seconds",
                0..=10800,
                0,
            ),
            Field::number(
                "expire",
                "Expire",
                "Maximum time to retry Emergency alerts, maximum 10800 seconds",
                0..=10800,
                0,
            ),
            Field::text("sound", "Sound", "Notification sound 0-62 (leave blank to use the default)")
                .advanced()
                .link("https://www.pushsafer.com/en/pushapi_ext#API-S"),
            Field::text(
                "vibration",
                "Vibration",
                "Vibration pattern 1-3 (leave blank to use the device default)",
            )
            .advanced()
            .link("https://www.pushsafer.com/en/pushapi_ext#API-V"),
            Field::text("icon", "Icon", "Icon number 1-181 (leave blank to use the default Pushsafer icon)")
                .advanced()
                .link("https://www.pushsafer.com/en/pushapi_ext#API-I"),
            Field::text(
                "iconColor",
                "Icon Color",
                "Icon color in hex format (leave blank to use the default Pushsafer icon color)",
            )
            .advanced()
            .link("https://www.pushsafer.com/en/pushapi_ext#API-C"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if c.str("priority") == "2" {
            if !(60..=10800).contains(&c.int("retry")) {
                problem(&mut out, "retry", "must be from 60 to 10800 seconds for emergency messages");
            }
            if !(60..=10800).contains(&c.int("expire")) {
                problem(&mut out, "expire", "must be from 60 to 10800 seconds for emergency messages");
            }
        }
        let ranged = |key: &str, low: i64, high: i64, out: &mut Problems| {
            let text = c.text(key);
            if !text.is_empty() && !text.parse::<i64>().is_ok_and(|n| (low..=high).contains(&n)) {
                problem(out, key, &format!("must be a number from {low} to {high}"));
            }
        };
        ranged("sound", 0, 62, &mut out);
        ranged("vibration", 1, 3, &mut out);
        ranged("icon", 1, 181, &mut out);
        let color = c.text("iconColor");
        if !color.is_empty() {
            let digits = color.strip_prefix('#').unwrap_or("");
            if !(matches!(digits.len(), 3 | 6) && digits.chars().all(|ch| ch.is_ascii_hexdigit())) {
                problem(&mut out, "iconColor", "must be a color like #1a2b3c");
            }
        }
        out
    },
    build: |settings| Ok(Box::new(Pushsafer(Cfg(settings.clone())))),
};

struct Pushsafer(Cfg);

impl Pushsafer {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let mut form: Vec<(&str, String)> = vec![
            ("k", c.str("apiKey").to_string()),
            ("d", c.list("deviceIds").join("|")),
            ("t", title.to_string()),
            ("m", text.to_string()),
            ("pr", c.str("priority").to_string()),
        ];
        if c.str("priority") == "2" {
            form.push(("re", c.int("retry").to_string()));
            form.push(("ex", c.int("expire").to_string()));
        }
        for (key, field) in [("s", "sound"), ("v", "vibration"), ("i", "icon"), ("c", "iconColor")] {
            if !c.text(field).is_empty() {
                form.push((key, c.text(field)));
            }
        }
        let request = built(Request::post("https://pushsafer.com/api"))?.form(&form).map_err(Error::from)?;
        net::send(ctx, "Pushsafer", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Pushsafer {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }
}

// ----- Signal -------------------------------------------------------------------------------

pub const SIGNAL: Kind = Kind {
    id: "Signal",
    name: "Signal",
    link: "https://www.signal.org/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::text("host", "Host", "").required().placeholder("localhost").default_value("localhost"),
            Field::number("port", "Port", "", 1..=65535, 8080).placeholder("8080"),
            Field::checkbox("useSsl", "Use SSL", "Connect to Signal over HTTPS instead of HTTP", false),
            Field::password(
                "senderNumber",
                "Sender Number",
                "Phone number of the sender register in signal-api",
            )
            .required(),
            Field::text("receiverId", "Group ID / Phone Number", "Group ID / Phone Number of the receiver")
                .required(),
            Field::text(
                "authUsername",
                "Username",
                "Username used to authenticate requests toward signal-api",
            ),
            Field::password(
                "authPassword",
                "Password",
                "Password used to authenticate requests toward signal-api",
            ),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Signal(Cfg(settings.clone())))),
};

struct Signal(Cfg);

impl Signal {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let url = format!("{}/v2/send", net::base_url(c.flag("useSsl"), c.str("host"), c.int("port"), ""));
        let payload = json!({
            "message": format!("{title}\n{text}\n"),
            "number": c.str("senderNumber"),
            "recipients": [c.str("receiverId")],
        });
        let mut request = built(Request::post(&url))?.json(&payload).map_err(Error::from)?;
        if !c.str("authUsername").is_empty() && !c.str("authPassword").is_empty() {
            request = built(
                request.header("Authorization", &net::basic(c.str("authUsername"), c.str("authPassword"))),
            )?;
        }
        let answer = net::exchange(ctx, "Signal", request).await?;
        if answer.status.is_success() {
            return Ok(());
        }
        if answer.status.as_u16() == 400
            && answer.body.to_lowercase().contains("plain http request was sent to https port")
        {
            return Err(Error::invalid("Signal: SSL seems to be required"));
        }
        if answer.status.as_u16() == 400
            && let Ok(error) = answer.json("Signal")
        {
            let said = error["error"].as_str().unwrap_or_default().to_lowercase();
            if said.contains("invalid group id") {
                return Err(Error::invalid(
                    "Signal: the group ID or phone number of the receiver is invalid",
                ));
            }
            if said.contains("invalid account") {
                return Err(Error::invalid("Signal: the sender number is not registered in signal-api"));
            }
        }
        Err(net::failure("Signal", answer.status, &answer.body))
    }
}

#[async_trait::async_trait]
impl Target for Signal {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }
}

// ----- Simplepush ---------------------------------------------------------------------------

pub const SIMPLEPUSH: Kind = Kind {
    id: "Simplepush",
    name: "Simplepush",
    link: "https://simplepush.io/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("key", "Key", "").required().link("https://simplepush.io/features"),
            Field::text("event", "Event", "Customize the behavior of push notifications")
                .link("https://simplepush.io/features"),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Simplepush(Cfg(settings.clone())))),
};

struct Simplepush(Cfg);

impl Simplepush {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let request = built(Request::post("https://api.simplepush.io/send"))?
            .form(&[("key", c.str("key")), ("event", c.str("event")), ("title", title), ("msg", text)])
            .map_err(Error::from)?;
        net::send(ctx, "Simplepush", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Simplepush {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let (_, note) = usage_and_note(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }
}

// ----- Telegram -----------------------------------------------------------------------------

pub const TELEGRAM: Kind = Kind {
    id: "Telegram",
    name: "Telegram",
    link: "https://telegram.org/",
    message: None,
    supports: COMMON,
    fields: |ctx| {
        vec![
            Field::password("botToken", "Bot Token", "").required().link("https://core.telegram.org/bots"),
            Field::text("chatId", "Chat ID", "You must start a conversation with the bot or add it to your group to receive messages")
                .required()
                .link("http://stackoverflow.com/a/37396871/882971"),
            Field::number(
                "topicId",
                "Topic ID",
                "Specify a Topic ID to send notifications to that topic. Leave blank to use the general topic (Supergroups only)",
                0..=i32::MAX as i64,
                0,
            )
            .link("https://stackoverflow.com/a/75178418"),
            Field::checkbox("sendSilently", "Send Silently", "Sends the message silently. Users will receive a notification with no sound", false),
            Field::checkbox(
                "includeAppNameInTitle",
                &format!("Include {} in Title", ctx.app.name),
                &format!("Optionally prefix message title with {} to differentiate notifications from different applications", ctx.app.name),
                false,
            ),
            Field::checkbox(
                "includeInstanceNameInTitle",
                "Include Instance Name in Title",
                "Optionally include Instance name in notification",
                false,
            )
            .advanced(),
            Field::multi_select(
                "metadataLinks",
                "Metadata Links",
                &format!("Add links to {} metadata when sending notifications", ctx.nouns()),
                &link_options(ctx),
                &[],
            ),
        ]
    },
    validate: |settings| {
        let mut out = Vec::new();
        if Cfg(settings.clone()).int("topicId") == 1 {
            problem(&mut out, "topicId", "Topic ID must be greater than 1 or empty");
        }
        out
    },
    build: |settings| Ok(Box::new(Telegram(Cfg(settings.clone())))),
};

struct Telegram(Cfg);

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl Telegram {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str, links: &[(String, String)]) -> Result<()> {
        let c = &self.0;
        // Telegram refuses a message of more than 4096 characters, counting a link by its
        // label.
        let title = cut_text(title, 256);
        let labels: usize = links.iter().map(|(label, _)| label.chars().count() + 1).sum();
        let text = cut_text(text, 4000_usize.saturating_sub(title.chars().count() + labels));
        let mut message = format!("<b>{}</b>\n{}\n", html(&title), html(&text));
        for (label, url) in links {
            message.push_str(&format!("<a href=\"{}\">{}</a>\n", html(url), html(label)));
        }
        let url = format!("https://api.telegram.org/bot{}/sendmessage", c.str("botToken"));
        let mut form: Vec<(&str, String)> = vec![
            ("chat_id", c.str("chatId").to_string()),
            ("parse_mode", "HTML".into()),
            ("text", message),
            ("disable_notification", c.flag("sendSilently").to_string()),
        ];
        if c.int("topicId") > 0 {
            form.push(("message_thread_id", c.int("topicId").to_string()));
        }
        let request = built(Request::post(&url))?.form(&form).map_err(Error::from)?;
        let answer = net::exchange(ctx, "Telegram", request).await?;
        if answer.status.is_success() {
            return Ok(());
        }
        if answer.status.as_u16() == 400
            && let Ok(error) = answer.json("Telegram")
        {
            let said = error["description"].as_str().unwrap_or_default();
            let lower = said.to_lowercase();
            if lower.contains("chat not found")
                || lower.contains("group chat was upgraded to a supergroup chat")
            {
                return Err(Error::invalid(format!("Telegram: the chat ID is not right: {said}")));
            }
            if lower.contains("message thread not found") {
                return Err(Error::invalid(format!("Telegram: the topic ID is not right: {said}")));
            }
            return Err(Error::invalid(format!("Telegram: {said}")));
        }
        Err(net::failure("Telegram", answer.status, &answer.body))
    }

    fn title(&self, ctx: &Ctx, note: &Note) -> String {
        let c = &self.0;
        let base = if c.flag("includeAppNameInTitle") { note.branded.clone() } else { note.title.clone() };
        if c.flag("includeInstanceNameInTitle") { format!("{base} - {}", ctx.app_title()) } else { base }
    }
}

#[async_trait::async_trait]
impl Target for Telegram {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let mediarr_core::announce::Body::Request { notice } = &announcement.body {
            let title = format!("{} - {}", notice.event.label(), notice.subject);
            let link = vec![(format!("View in {}", ctx.app_title()), crate::request::link(ctx, notice))];
            return self.push(ctx, &title, &crate::request::text(notice), &link).await;
        }
        let (usage, note) = usage_and_note(ctx, announcement);
        let chosen =
            announcement.title().map(|t| links(t, &usage, &self.0.list("metadataLinks"))).unwrap_or_default();
        self.push(ctx, &self.title(ctx, &note), &note.body, &chosen).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let note = Note {
            kind: mediarr_core::announce::AnnouncementKind::Grab,
            title: "Test Notification".into(),
            branded: format!("{} - Test Notification", ctx.app.name),
            body: String::new(),
        };
        self.push(ctx, &self.title(ctx, &note), &format!("This is a test message from {}", ctx.app.name), &[])
            .await
    }
}
