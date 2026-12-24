//! What every target is built from and does.

use std::collections::BTreeMap;
use std::sync::Arc;

use mediarr_core::announce::{Announcement, AnnouncementKind};
use mediarr_core::host::HostSettings;
use mediarr_core::ui::UiSettings;
use mediarr_fs::Fs;
use mediarr_http::HttpClient;
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::fields::Field;
use crate::usage::NotificationUse;

/// What the application tells about itself in messages.
#[derive(Debug, Clone)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub application_url: String,
}

/// What a target needs to do its work.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub http: HttpClient,
    pub fs: Fs,
    /// One for each media type that declared one.
    pub uses: Arc<Vec<(String, NotificationUse)>>,
    pub app: AppInfo,
    /// The installation's settings: the application's name and address as people know it.
    pub settings: mediarr_core::settings::SettingsStore,
    pub db: mediarr_db::Db,
    /// For what a payload names beyond what an announcement carries.
    pub library: mediarr_core::media::library::Library,
    /// For what is left of a title when a file of it is deleted.
    pub files: mediarr_core::files::MediaFiles,
    /// The keys Web Push messages are signed with.
    pub vapid: Arc<crate::webpush::Vapid>,
}

impl Ctx {
    /// The application's name in messages: the instance name, else `Mediarr`.
    pub fn app_title(&self) -> String {
        let host = self.settings.get::<HostSettings>();
        let ui = self.settings.get::<UiSettings>();
        // The name under Interface counts while the one under Host is the default.
        let title = ui.application_title.trim();
        if host.instance_name() == self.app.name && !title.is_empty() {
            title.to_string()
        } else {
            host.instance_name().to_string()
        }
    }

    /// The address people were said to reach the application at, when one was set.
    pub fn public_url(&self) -> Option<String> {
        if let Some(url) = self.settings.get::<HostSettings>().application_url() {
            return Some(url.to_string());
        }
        let ui = self.settings.get::<UiSettings>();
        let url = ui.application_url.trim().trim_end_matches('/');
        (!url.is_empty()).then(|| url.to_string())
    }

    /// The address links are made from: the one that was set, else the address the
    /// application listens on.
    pub fn app_url(&self) -> String {
        self.public_url().unwrap_or_else(|| self.app.application_url.clone())
    }

    /// The use of the media type an announcement is about; for those that are about none
    /// (health, updates), the first media type's.
    pub fn usage(&self, media_type: Option<&str>) -> NotificationUse {
        media_type
            .and_then(|m| self.uses.iter().find(|(id, _)| id == m).map(|(_, u)| *u))
            .or_else(|| self.uses.first().map(|(_, u)| *u))
            .unwrap_or(FALLBACK)
    }

    pub fn usage_of(&self, announcement: &Announcement) -> NotificationUse {
        self.usage(announcement.title().map(|t| t.media_type.as_str()))
    }

    /// The uses to word something about `media_type` with: its own, and for what is about no
    /// media type every one, so that a script or a receiver written for any of them finds its
    /// names.
    pub fn usages(&self, media_type: Option<&str>) -> Vec<NotificationUse> {
        let own = media_type.and_then(|m| self.uses.iter().find(|(id, _)| id == m));
        let found: Vec<NotificationUse> = match own {
            Some((_, usage)) => vec![*usage],
            None => self.uses.iter().map(|(_, u)| *u).collect(),
        };
        if found.is_empty() { vec![FALLBACK] } else { found }
    }

    /// The same for a notification that is told about some media types only, so that what is
    /// about none is worded for those.
    pub fn limited_to(&self, media_types: &[String]) -> Self {
        let mut ctx = self.clone();
        let uses: Vec<_> = self.uses.iter().filter(|(id, _)| media_types.contains(id)).cloned().collect();
        if !uses.is_empty() {
            ctx.uses = Arc::new(uses);
        }
        ctx
    }

    /// The words of every media type, for help texts: `movie`, or `movie / series`.
    pub fn nouns(&self) -> String {
        let mut nouns: Vec<String> = self.uses.iter().map(|(_, u)| u.noun()).collect();
        nouns.dedup();
        if nouns.is_empty() { "title".into() } else { nouns.join(" / ") }
    }
}

/// Used when no media type declared anything, which only a build without media types sees.
const FALLBACK: NotificationUse = NotificationUse {
    label: "Title",
    env_prefix: "Mediarr",
    env_title: "Title",
    date_variables: &["Release_Date"],
    plex_section: "movie",
    emby_item: "Movie",
    kodi: None,
    trakt_list: None,
    notifiarr_app: "mediarr",
    links: &[],
    items: None,
};

/// Settings a target changed while it worked, such as a token it renewed.
#[derive(Debug, Clone)]
pub struct Renewal {
    /// The setting that was used up to get the new ones, and the value it had. The new ones
    /// are stored only while this is what is stored: not over another sign-in, and not those
    /// of a sign-in that was tried and not saved.
    pub spent: (&'static str, Value),
    /// The settings that changed, and no others.
    pub settings: Map<String, Value>,
}

/// A target made from settings, ready to be told things.
#[async_trait::async_trait]
pub trait Target: Send + Sync {
    /// Tells the target about an announcement of a kind it supports.
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()>;

    /// Checks that the settings work, sending a test message where there is a way to.
    async fn test(&self, ctx: &Ctx) -> Result<()>;

    /// An action of the settings form: asking the service for choices, signing in.
    async fn action(&self, _ctx: &Ctx, name: &str, _query: &BTreeMap<String, String>) -> Result<Value> {
        Err(Error::invalid(format!("there is no action named {name}")))
    }

    /// Whether a delivery takes as long as the target itself allows, in place of the usual
    /// limit: a program the user wrote has a limit of its own.
    fn keeps_its_own_time(&self) -> bool {
        false
    }

    /// What went wrong with an event the target did take, to be shown with the notification
    /// without counting against it.
    fn complaint(&self) -> Option<String> {
        None
    }

    /// The sign-in the target renewed while it worked, to be stored.
    fn renewal(&self) -> Option<Renewal> {
        None
    }

    /// Mails one message to the addresses of the settings, for kinds that send email: how
    /// account mail (a password reset, a new user's password) is sent.
    async fn mail_message(&self, _ctx: &Ctx, _subject: &str, _text: &str) -> Result<()> {
        Err(Error::invalid("this notification does not send email"))
    }
}

/// One kind of target.
#[derive(Clone, Copy)]
pub struct Kind {
    /// Stored with every notification of this kind: upstream's implementation name.
    pub id: &'static str,
    pub name: &'static str,
    /// The service's own site.
    pub link: &'static str,
    /// Said above the form, for kinds that need a warning.
    pub message: Option<&'static str>,
    /// The announcements the target is told about.
    pub supports: &'static [AnnouncementKind],
    pub fields: fn(&Ctx) -> Vec<Field>,
    /// Rules of the settings that a form description cannot hold; returns the key of the field
    /// at fault with what is wrong.
    pub validate: fn(&Value) -> Vec<(String, String)>,
    pub build: fn(&Value) -> Result<Box<dyn Target>>,
}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kind").field("id", &self.id).finish()
    }
}

impl Kind {
    pub fn supports(&self, kind: AnnouncementKind) -> bool {
        self.supports.contains(&kind)
    }
}

/// Every announcement but renames and additions of titles: what most services are told.
pub const COMMON: &[AnnouncementKind] = &[
    AnnouncementKind::Grab,
    AnnouncementKind::Download,
    AnnouncementKind::Upgrade,
    AnnouncementKind::TitleAdded,
    AnnouncementKind::TitleDelete,
    AnnouncementKind::FileDelete,
    AnnouncementKind::FileDeleteForUpgrade,
    AnnouncementKind::HealthIssue,
    AnnouncementKind::HealthRestored,
    AnnouncementKind::ApplicationUpdate,
    AnnouncementKind::ManualInteractionRequired,
    AnnouncementKind::ImportComplete,
    AnnouncementKind::SubtitleDownload,
    AnnouncementKind::ItemDelete,
    AnnouncementKind::DownloadFailure,
    AnnouncementKind::ImportFailure,
    AnnouncementKind::Maintenance,
    AnnouncementKind::Request,
];

/// Everything.
pub const ALL: &[AnnouncementKind] = &AnnouncementKind::ALL;
