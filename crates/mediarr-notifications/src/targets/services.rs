//! PushBullet, Slack and the targets that send email: Email (SMTP), Mailgun and SendGrid.

use mediarr_core::announce::{Announcement, AnnouncementKind, Body};
use mediarr_http::Request;
use mediarr_http::mail::{Encryption, Mail, MailServer};
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field, valid_email};
use crate::message::{Note, describe, headline, reason_text};
use crate::model::{COMMON, Ctx, Kind, Target};
use crate::net::{self, built};
use crate::request;

type Problems = Vec<(String, String)>;

fn problem(list: &mut Problems, key: &str, message: &str) {
    list.push((key.to_string(), message.to_string()));
}

/// The setting of kinds that can show a poster in request notices.
pub fn request_poster_field() -> Field {
    Field::checkbox("embedPoster", "Embed Poster", "Show the poster in request and issue notices", true)
}

fn note_of(ctx: &Ctx, announcement: &Announcement) -> Note {
    describe(announcement, &ctx.usage_of(announcement), &ctx.app)
}

// ----- PushBullet ---------------------------------------------------------------------------

pub const PUSHBULLET: Kind = Kind {
    id: "PushBullet",
    name: "Pushbullet",
    link: "https://www.pushbullet.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "Access Token", "")
                .required()
                .link("https://www.pushbullet.com/#settings/account"),
            Field::devices(
                "deviceIds",
                "Device IDs",
                "List of device IDs (leave blank to send to all devices)",
                "getDevices",
            )
            .placeholder("123456789,987654321"),
            Field::text_list("channelTags", "Channel Tags", "List of Channel Tags to send notifications to")
                .placeholder("Channel1234,Channel4321"),
            Field::text(
                "senderId",
                "Sender ID",
                "The device ID to send notifications from, use device_iden in the device's URL on pushbullet.com (leave blank to send from yourself)",
            ),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(PushBullet(Cfg(settings.clone())))),
};

struct PushBullet(Cfg);

impl PushBullet {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let auth = net::basic(c.str("apiKey"), "");
        let mut targets: Vec<Vec<(&str, String)>> = Vec::new();
        let channels = c.list("channelTags");
        let devices = c.list("deviceIds");
        if !channels.is_empty() {
            targets.extend(channels.into_iter().map(|tag| vec![("channel_tag", tag)]));
        } else if !devices.is_empty() {
            for device in devices {
                targets.push(vec![if device.parse::<i64>().is_ok() {
                    ("device_id", device)
                } else {
                    ("device_iden", device)
                }]);
            }
        } else {
            targets.push(Vec::new());
        }
        let mut failed = None;
        for mut form in targets {
            form.push(("type", "note".into()));
            form.push(("title", title.to_string()));
            form.push(("body", text.to_string()));
            if !c.text("senderId").is_empty() {
                form.push(("source_device_iden", c.text("senderId")));
            }
            let request = built(Request::post("https://api.pushbullet.com/v2/pushes"))?
                .header("Authorization", &auth)
                .and_then(|r| r.form(&form))
                .map_err(Error::from)?;
            if let Err(error) = net::send(ctx, "Pushbullet", request).await {
                failed = Some(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

#[async_trait::async_trait]
impl Target for PushBullet {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let Body::Request { notice } = &announcement.body {
            let mut text = request::text(notice);
            text.push_str(&format!("\n{}", request::link(ctx, notice)));
            return self.push(ctx, &format!("{} - {}", notice.event.label(), notice.subject), &text).await;
        }
        let note = note_of(ctx, announcement);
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

    async fn action(
        &self,
        ctx: &Ctx,
        name: &str,
        _query: &std::collections::BTreeMap<String, String>,
    ) -> Result<Value> {
        if name != "getDevices" {
            return Err(Error::invalid(format!("there is no action named {name}")));
        }
        if self.0.str("apiKey").is_empty() {
            return Ok(json!({ "options": [] }));
        }
        let request = built(Request::get("https://api.pushbullet.com/v2/devices"))?
            .header("Authorization", &net::basic(self.0.str("apiKey"), ""))
            .map_err(Error::from)?;
        let answer = net::json(ctx, "Pushbullet", request).await?;
        let mut options: Vec<(String, String)> = answer["devices"]
            .as_array()
            .map(|devices| {
                devices
                    .iter()
                    .filter(|d| d["active"].as_bool().unwrap_or(true))
                    .filter_map(|d| {
                        Some((
                            d["iden"].as_str()?.to_string(),
                            d["nickname"].as_str().filter(|n| !n.is_empty())?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        options.sort_by_key(|(_, name)| name.to_lowercase());
        Ok(
            json!({ "options": options.into_iter().map(|(value, label)| json!({ "value": value, "label": label })).collect::<Vec<_>>() }),
        )
    }
}

// ----- Slack --------------------------------------------------------------------------------

pub const SLACK: Kind = Kind {
    id: "Slack",
    name: "Slack",
    link: "https://my.slack.com/services/new/incoming-webhook/",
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
        AnnouncementKind::SubtitleDownload,
        AnnouncementKind::Maintenance,
        AnnouncementKind::Request,
    ],
    fields: |_| {
        vec![
            Field::url("webHookUrl", "Webhook URL", "Slack channel webhook url")
                .required()
                .secret()
                .link("https://my.slack.com/services/new/incoming-webhook/"),
            Field::text("username", "Username", "Username to post to Slack as")
                .required()
                .default_value("Mediarr"),
            Field::text(
                "icon",
                "Icon",
                "Change the icon that is used for messages posted to Slack (Emoji or URL)",
            )
            .link("http://www.emoji-cheat-sheet.com/"),
            Field::text(
                "channel",
                "Channel",
                "Overrides the default channel for the incoming webhook (#other-channel)",
            ),
            request_poster_field(),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Slack(Cfg(settings.clone())))),
};

struct Slack(Cfg);

fn attachment(title: &str, text: &str, color: Option<&str>) -> Value {
    // Release titles and server messages are text as well, not Slack's marks.
    let (title, text) = (request::slack_escape(title), request::slack_escape(text));
    let mut item = json!({ "title": title, "text": text, "fallback": text });
    if let Some(color) = color {
        item["color"] = color.into();
    }
    item
}

impl Slack {
    async fn push(&self, ctx: &Ctx, text: &str, attachments: Vec<Value>) -> Result<()> {
        let c = &self.0;
        let mut payload = json!({ "username": c.str("username"), "text": request::slack_escape(text) });
        if !attachments.is_empty() {
            payload["attachments"] = attachments.into();
        }
        let icon = c.text("icon");
        if icon.starts_with(':') && icon.ends_with(':') && icon.len() > 1 {
            payload["icon_emoji"] = icon.into();
        } else if !icon.is_empty() {
            payload["icon_url"] = icon.into();
        }
        if !c.text("channel").is_empty() {
            payload["channel"] = c.text("channel").into();
        }
        let request = built(Request::post(c.str("webHookUrl")))?.json(&payload).map_err(Error::from)?;
        net::send(ctx, "Slack", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Slack {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = note_of(ctx, announcement);
        match &announcement.body {
            Body::Request { notice } => {
                let payload = request::slack_payload(ctx, &self.0, notice);
                let request =
                    built(Request::post(self.0.str("webHookUrl")))?.json(&payload).map_err(Error::from)?;
                net::send(ctx, "Slack", request).await.map(drop)
            }
            Body::Grab { title, .. } => {
                self.push(
                    ctx,
                    &format!("Grabbed: {}", note.body),
                    vec![attachment(&title.name, &note.body, Some("warning"))],
                )
                .await
            }
            Body::ReleaseGrab { release } => {
                self.push(
                    ctx,
                    &format!("Grabbed: {}", note.body),
                    vec![attachment(&release.title, &note.body, Some("warning"))],
                )
                .await
            }
            Body::Download { title, .. } | Body::ImportComplete { title, .. } => {
                self.push(
                    ctx,
                    &format!("Imported: {}", note.body),
                    vec![attachment(&title.name, &note.body, Some("good"))],
                )
                .await
            }
            Body::Rename { title, files } => {
                let items = files
                    .iter()
                    .map(|f| {
                        attachment(
                            &title.name,
                            &format!("{} renamed to {}", f.previous_relative_path, f.file.relative_path),
                            None,
                        )
                    })
                    .collect();
                self.push(ctx, "Renamed", items).await
            }
            Body::FileDelete { title, file, .. } => {
                let path = format!(
                    "{}/{}",
                    title.path.as_deref().unwrap_or("").trim_end_matches('/'),
                    file.relative_path
                );
                self.push(
                    ctx,
                    &format!("{} File Deleted", ctx.usage_of(announcement).label),
                    vec![attachment(&title.name, &path, None)],
                )
                .await
            }
            Body::TitleDelete { title, deleted_files, .. } => {
                let text = crate::message::deleted_text(&ctx.usage_of(announcement), *deleted_files);
                self.push(
                    ctx,
                    &format!("{} Deleted", ctx.usage_of(announcement).label),
                    vec![attachment(&title.name, &text, None)],
                )
                .await
            }
            Body::HealthIssue { issue } => {
                let color = if issue.level == "warning" { "warning" } else { "danger" };
                self.push(ctx, "Health Issue", vec![attachment(&issue.source, &issue.message, Some(color))])
                    .await
            }
            Body::HealthRestored { issue } => {
                self.push(
                    ctx,
                    "Health Issue Resolved",
                    vec![attachment(
                        &issue.source,
                        &format!("The following issue is now resolved: {}", issue.message),
                        Some("good"),
                    )],
                )
                .await
            }
            Body::ApplicationUpdate { message, .. } => {
                self.push(ctx, "Application Updated", vec![attachment(&ctx.app.name, message, Some("good"))])
                    .await
            }
            Body::ManualInteractionRequired { .. } => {
                self.push(
                    ctx,
                    "Manual Interaction Required",
                    vec![attachment(&ctx.app.name, &note.body, Some("warning"))],
                )
                .await
            }
            Body::SubtitleDownload { .. } => {
                self.push(ctx, &note.title, vec![attachment(&ctx.app.name, &note.body, Some("good"))]).await
            }
            Body::ItemDelete { title, .. } | Body::Retag { title, .. } => {
                self.push(ctx, &note.title, vec![attachment(&title.name, &note.body, None)]).await
            }
            Body::DownloadFailure { .. } | Body::ImportFailure { .. } => {
                self.push(ctx, &note.title, vec![attachment(&ctx.app.name, &note.body, Some("danger"))]).await
            }
            Body::Maintenance { source, .. } => {
                self.push(ctx, &note.title, vec![attachment(source, &note.body, Some("warning"))]).await
            }
            Body::TitleAdded { .. } => Ok(()),
        }
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            &format!("Test message from {} posted at {}", ctx.app.name, mediarr_db::now().to_rfc2822()),
            Vec::new(),
        )
        .await
    }
}

// ----- Email --------------------------------------------------------------------------------

pub const EMAIL: Kind = Kind {
    id: "Email",
    name: "Email",
    link: "",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::text("server", "Server", "Hostname or IP of Email server")
                .required()
                .placeholder("smtp.gmail.com"),
            Field::number("port", "Port", "", 1..=65535, 587),
            Field::select(
                "useEncryption",
                "Use Encryption",
                "Use encryption when the server offers it, always require it, or never use it. On port 465 the connection is encrypted from the start unless this is set to never; on other ports StartTLS is used.",
                &[
                    ("preferred", "Use encryption if available"),
                    ("always", "Always use encryption"),
                    ("never", "Never use encryption"),
                ],
                "preferred",
            ),
            Field::text("username", "Username", ""),
            Field::password("password", "Password", ""),
            Field::text("from", "From Address", "").required().placeholder("example@email.com"),
            Field::text_list("to", "Recipient Address(es)", "Comma separated list of email recipients")
                .placeholder("example@email.com,example1@email.com"),
            Field::text_list("cc", "CC Address(es)", "Comma separated list of email cc recipients")
                .placeholder("example@email.com,example1@email.com")
                .advanced(),
            Field::text_list("bcc", "BCC Address(es)", "Comma separated list of email bcc recipients")
                .placeholder("example@email.com,example1@email.com")
                .advanced(),
            request_poster_field(),
            Field::checkbox(
                "usePublicLogo",
                "Use the Logo in Request Email",
                "Show the application's logo, served from the application URL, at the top of request email",
                false,
            )
            .advanced(),
            // Read by nothing: users are asked for an address by the setting under Users. It
            // stays a setting so that stored notifications that hold it can still be saved.
            Field::checkbox("userEmailRequired", "Require User Email", "", false).hidden(),
            // A key has many lines, which a password box would take out.
            Field::text_area(
                "pgpPrivateKey",
                "PGP Private Key",
                "Sign request email with this armored PGP private key (uses the gpg program on this machine)",
            )
            .secret()
            .advanced(),
            Field::password("pgpPassword", "PGP Password", "The passphrase of the PGP private key")
                .advanced(),
            Field::text("pgpKey", "PGP Public Key", "Set by each user: email to them is encrypted with it")
                .hidden(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        for key in ["to", "cc", "bcc"] {
            if c.list(key).iter().any(|a| !valid_email(a)) {
                problem(&mut out, key, "must be email addresses");
            }
        }
        if !c.text("pgpPrivateKey").is_empty()
            && !c.text("pgpPrivateKey").contains("BEGIN PGP PRIVATE KEY BLOCK")
        {
            problem(&mut out, "pgpPrivateKey", "must be an armored PGP private key");
        }
        out
    },
    build: |settings| Ok(Box::new(Email(Cfg(settings.clone())))),
};

struct Email(Cfg);

/// The text and HTML of a message as they are handed on: where the settings ask for PGP,
/// only the armored text, so that nothing of the message goes out beside it.
async fn pgp_applied(ctx: &Ctx, cfg: &Cfg, text: &str, html: String) -> Result<(String, Option<String>)> {
    Ok(match crate::pgp::protect(ctx, cfg, text).await? {
        Some(armored) => (armored, None),
        None => (text.to_string(), Some(html)),
    })
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn html_body(title: &str, text: &str) -> String {
    format!(
        "<html><body><h3>{}</h3><p>{}</p></body></html>",
        escape_html(title),
        escape_html(text).replace('\n', "<br>")
    )
}

impl Email {
    fn addressed(&self) -> bool {
        let c = &self.0;
        !(c.list("to").is_empty() && c.list("cc").is_empty() && c.list("bcc").is_empty())
    }

    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        if !self.addressed() {
            return Err(Error::invalid("Email: give at least one recipient address"));
        }
        self.mail(ctx, title, text, html_body(title, text)).await
    }

    async fn mail(&self, ctx: &Ctx, title: &str, text: &str, html: String) -> Result<()> {
        let c = &self.0;
        let (text, html) = pgp_applied(ctx, c, text, html).await?;
        let server = MailServer {
            host: c.text("server"),
            port: c.int("port") as u16,
            encryption: match c.str("useEncryption") {
                "always" => Encryption::Always,
                "never" => Encryption::Never,
                _ => Encryption::Preferred,
            },
            username: c.text("username"),
            password: c.str("password").to_string(),
        };
        let mail = Mail {
            from: c.text("from"),
            to: c.list("to"),
            cc: c.list("cc"),
            bcc: c.list("bcc"),
            subject: title.to_string(),
            text,
            html,
        };
        ctx.http.send_mail(&server, &mail).await.map_err(Error::from)
    }
}

#[async_trait::async_trait]
impl Target for Email {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let Body::Request { notice } = &announcement.body {
            // A notice is mailed to the notification's own addresses when it has any; each
            // user's copy is sent with settings made for them, which name only their address.
            if !self.addressed() {
                return Ok(());
            }
            let to = notice.recipients.first().filter(|_| notice.recipients.len() == 1);
            let (subject, text, html) = request::email(ctx, &self.0, notice, to);
            return self.mail(ctx, &subject, &text, html).await;
        }
        let note = note_of(ctx, announcement);
        let text = match &announcement.body {
            Body::FileDelete { title, file, reason, .. } => {
                format!("{}\n{}\nReason: {}", headline(title), file.path, reason_text(*reason))
            }
            _ => note.body.clone(),
        };
        self.push(ctx, &note.branded, &text).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            &format!("{} - Test Notification", ctx.app.name),
            &format!("This is a test message from {}", ctx.app.name),
        )
        .await
    }

    async fn mail_message(&self, ctx: &Ctx, subject: &str, text: &str) -> Result<()> {
        self.push(ctx, subject, text).await
    }
}

// ----- Mailgun ------------------------------------------------------------------------------

pub const MAILGUN: Kind = Kind {
    id: "MailGun",
    name: "Mailgun",
    link: "https://mailgun.com",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "The API key generated from MailGun").required(),
            Field::checkbox(
                "useEuEndpoint",
                "Use EU Endpoint",
                "Enable to use the EU MailGun endpoint",
                false,
            ),
            Field::text("from", "From Address", "").required(),
            Field::text("senderDomain", "Sender Domain", "").required(),
            Field::text_list("recipients", "Recipient Address(es)", "")
                .required()
                .placeholder("example@email.com,example1@email.com"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if c.list("recipients").iter().any(|a| !valid_email(a)) {
            problem(&mut out, "recipients", "must be email addresses");
        }
        out
    },
    build: |settings| Ok(Box::new(Mailgun(Cfg(settings.clone())))),
};

struct Mailgun(Cfg);

impl Mailgun {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let base = if c.flag("useEuEndpoint") {
            "https://api.eu.mailgun.net/v3"
        } else {
            "https://api.mailgun.net/v3"
        };
        let mut form: Vec<(&str, String)> = vec![("from", c.text("from"))];
        form.extend(c.list("recipients").into_iter().map(|r| ("to", r)));
        form.push(("subject", title.to_string()));
        let (text, html) = pgp_applied(ctx, c, text, html_body(title, text)).await?;
        form.push(("text", text));
        form.extend(html.map(|html| ("html", html)));
        let url = format!("{base}/{}/messages", c.text("senderDomain"));
        let request = built(Request::post(&url))?
            .header("Authorization", &net::basic("api", c.str("apiKey")))
            .and_then(|r| r.form(&form))
            .map_err(Error::from)?;
        net::send(ctx, "Mailgun", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Mailgun {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = note_of(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(
            ctx,
            "Test Notification",
            &format!("This is a test message from {}, though Mailgun.", ctx.app.name),
        )
        .await
    }

    async fn mail_message(&self, ctx: &Ctx, subject: &str, text: &str) -> Result<()> {
        self.push(ctx, subject, text).await
    }
}

// ----- SendGrid -----------------------------------------------------------------------------

pub const SENDGRID: Kind = Kind {
    id: "SendGrid",
    name: "SendGrid",
    link: "https://sendgrid.com/",
    message: None,
    supports: COMMON,
    fields: |_| {
        vec![
            Field::password("apiKey", "API Key", "The API Key generated by SendGrid")
                .required()
                .link("https://sendgrid.com/docs/ui/account-and-settings/api-keys/#creating-an-api-key"),
            Field::text("from", "From Address", "").required(),
            Field::text_list("recipients", "Recipient Address(es)", "")
                .required()
                .placeholder("example@email.com,example1@email.com"),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out = Vec::new();
        if !valid_email(c.str("from")) {
            problem(&mut out, "from", "must be an email address");
        }
        if c.list("recipients").iter().any(|a| !valid_email(a)) {
            problem(&mut out, "recipients", "must be email addresses");
        }
        out
    },
    build: |settings| Ok(Box::new(SendGrid(Cfg(settings.clone())))),
};

struct SendGrid(Cfg);

impl SendGrid {
    async fn push(&self, ctx: &Ctx, title: &str, text: &str) -> Result<()> {
        let c = &self.0;
        let (text, html) = pgp_applied(ctx, c, text, html_body(title, text)).await?;
        let mut content = vec![json!({ "type": "text/plain", "value": text })];
        content.extend(html.map(|html| json!({ "type": "text/html", "value": html })));
        let payload = json!({
            "from": { "email": c.text("from") },
            "personalizations": [{
                "to": c.list("recipients").into_iter().map(|r| json!({ "email": r })).collect::<Vec<_>>(),
                "subject": title,
            }],
            "content": content,
        });
        let request = built(Request::post("https://api.sendgrid.com/v3/mail/send"))?
            .header("Authorization", &format!("Bearer {}", c.str("apiKey")))
            .and_then(|r| r.json(&payload))
            .map_err(Error::from)?;
        net::send(ctx, "SendGrid", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for SendGrid {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let note = note_of(ctx, announcement);
        self.push(ctx, &note.title, &note.body).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.push(ctx, "Test Notification", &format!("This is a test message from {}", ctx.app.name)).await
    }

    async fn mail_message(&self, ctx: &Ctx, subject: &str, text: &str) -> Result<()> {
        self.push(ctx, subject, text).await
    }
}
