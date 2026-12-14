//! The users service: one handle to everything of this crate, put into the core under its
//! type. Its parts are in the modules beside this one, each adding methods.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use mediarr_core::Core;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use mediarr_mediaservers::MediaServers;
use mediarr_metadata::Gateway;

use crate::entity::{request, user};
use crate::error::{Error, Result};
use crate::model::{UserBrief, UserPreferences, UserType, UserView};
use crate::permissions;
use crate::settings::{AuthMethod, AuthSettings, MediaRequestSettings};

/// Who is asking, as the server found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub user: user::Model,
    /// How they were recognised: `session`, `apiKey`, `basic`, `external`, `none`, `local`.
    pub via: &'static str,
    /// The stored id of the session, when signed in with one.
    pub session: Option<String>,
}

impl Identity {
    pub fn id(&self) -> i64 {
        self.user.id
    }

    pub fn permissions(&self) -> i64 {
        if self.user.is_owner { permissions::ALL } else { self.user.permissions }
    }

    pub fn has(&self, permission: i64) -> bool {
        permissions::has(self.permissions(), permission)
    }

    pub fn has_any(&self, wanted: &[i64]) -> bool {
        permissions::has_any(self.permissions(), wanted)
    }

    /// Fails unless the user holds `permission`.
    pub fn require(&self, permission: i64, what: &str) -> Result<()> {
        if self.has(permission) { Ok(()) } else { Err(Error::forbidden(format!("you may not {what}"))) }
    }

    pub fn require_any(&self, wanted: &[i64], what: &str) -> Result<()> {
        if self.has_any(wanted) { Ok(()) } else { Err(Error::forbidden(format!("you may not {what}"))) }
    }
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub core: Core,
    /// Recently checked Basic credentials, by their digest: the user and when.
    pub basic: Mutex<HashMap<String, (i64, Instant)>>,
    /// The Plex PINs handed out, and when: only these are asked about.
    pub pins: Mutex<HashMap<i64, Instant>>,
    /// Failed sign-ins by address, to slow down guessing.
    pub failures: Mutex<HashMap<String, (u32, Instant)>>,
}

#[derive(Debug, Clone)]
pub struct Users {
    pub(crate) inner: Arc<Inner>,
}

impl Users {
    pub fn new(core: Core) -> Self {
        Self {
            inner: Arc::new(Inner {
                core,
                basic: Mutex::new(HashMap::new()),
                pins: Mutex::new(HashMap::new()),
                failures: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) fn core(&self) -> &Core {
        &self.inner.core
    }

    pub(crate) fn conn(&self) -> &mediarr_db::sea_orm::DatabaseConnection {
        self.inner.core.db().conn()
    }

    /// The sign-in settings in force: the stored ones, with what the operator fixed on the
    /// command line, in the environment or in the configuration file taking precedence. The
    /// trusted proxies of both places count.
    pub fn auth_settings(&self) -> AuthSettings {
        let mut settings = self.inner.core.settings().get::<AuthSettings>();
        let fixed = &self.inner.core.config().auth;
        if let Some(method) = fixed.method.as_deref() {
            settings.method = match method {
                "none" => AuthMethod::None,
                "basic" => AuthMethod::Basic,
                "external" => AuthMethod::External,
                _ => AuthMethod::Forms,
            };
        }
        for proxy in &fixed.trusted_proxies {
            if !settings.trusted_proxies.contains(proxy) {
                settings.trusted_proxies.push(proxy.clone());
            }
        }
        if let Some(header) = &fixed.user_header {
            settings.external_user_header = header.clone();
        }
        settings
    }

    pub fn request_settings(&self) -> MediaRequestSettings {
        self.inner.core.settings().get::<MediaRequestSettings>()
    }

    pub(crate) fn gateway(&self) -> Result<Arc<Gateway>> {
        self.inner
            .core
            .service::<Gateway>()
            .ok_or_else(|| Error::Unavailable("the metadata gateway is not running".into()))
    }

    pub(crate) fn servers(&self) -> Result<Arc<MediaServers>> {
        self.inner
            .core
            .service::<MediaServers>()
            .ok_or_else(|| Error::Unavailable("the media servers are not running".into()))
    }

    pub(crate) async fn user_row(&self, id: i64) -> Result<user::Model> {
        user::Entity::find_by_id(id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("user {id}")))
    }

    /// How many users there are.
    pub async fn user_count(&self) -> Result<u64> {
        Ok(user::Entity::find().count(self.conn()).await?)
    }

    pub(crate) async fn owner(&self) -> Result<Option<user::Model>> {
        Ok(user::Entity::find().filter(user::Column::IsOwner.eq(true)).one(self.conn()).await?)
    }

    pub(crate) fn display_name(row: &user::Model) -> String {
        row.display_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| row.plex_username.clone())
            .or_else(|| row.media_server_username.clone())
            .unwrap_or_else(|| row.username.clone())
    }

    pub(crate) fn brief_of(row: &user::Model) -> UserBrief {
        UserBrief { id: row.id, display_name: Self::display_name(row), avatar: row.avatar.clone() }
    }

    /// Short views of users by id; an id that is gone is named as a removed user.
    pub(crate) async fn briefs(&self, mut ids: Vec<i64>) -> Result<BTreeMap<i64, UserBrief>> {
        ids.sort_unstable();
        ids.dedup();
        let rows = user::Entity::find().filter(user::Column::Id.is_in(ids.clone())).all(self.conn()).await?;
        let mut out: BTreeMap<i64, UserBrief> =
            rows.iter().map(|row| (row.id, Self::brief_of(row))).collect();
        for id in ids {
            out.entry(id).or_insert_with(|| UserBrief {
                id,
                display_name: format!("Removed user {id}"),
                avatar: None,
            });
        }
        Ok(out)
    }

    pub(crate) fn preferences_of(row: &user::Model) -> UserPreferences {
        serde_json::from_value(row.settings.clone()).unwrap_or_default()
    }

    pub(crate) async fn view_of(&self, row: &user::Model) -> Result<UserView> {
        let count = request::Entity::find()
            .filter(request::Column::RequestedBy.eq(row.id))
            .count(self.conn())
            .await?;
        Ok(Self::view_with(row, count))
    }

    pub(crate) fn view_with(row: &user::Model, request_count: u64) -> UserView {
        UserView {
            id: row.id,
            username: row.username.clone(),
            display_name: Self::display_name(row),
            email: row.email.clone(),
            avatar: row.avatar.clone(),
            user_type: UserType::parse(&row.user_type),
            permissions: if row.is_owner { permissions::ALL } else { row.permissions },
            is_owner: row.is_owner,
            disabled: row.disabled,
            has_password: row.password_hash.is_some(),
            plex_username: row.plex_username.clone(),
            media_server_username: row.media_server_username.clone(),
            request_count,
            created_at: row.created_at,
            last_login_at: row.last_login_at,
        }
    }

    /// The ids of the users who hold any of `wanted`, for telling them about something.
    pub(crate) async fn holders(&self, wanted: &[i64]) -> Result<Vec<i64>> {
        Ok(user::Entity::find()
            .filter(user::Column::Disabled.eq(false))
            .all(self.conn())
            .await?
            .into_iter()
            .filter(|row| row.is_owner || permissions::has_any(row.permissions, wanted))
            .map(|row| row.id)
            .collect())
    }
}
