//! Managing users: the list, changes, permissions, settings, quotas, and importing the
//! accounts of the media servers.

use chrono::Utc;
use mediarr_core::Action;
use mediarr_core::paging::Paging;
use mediarr_db::sea_orm;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::NullOrdering;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, FromQueryResult, Order, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect,
};
use mediarr_mediaservers::model::MediaServerKind;

use crate::auth::{NewUser, check_email, check_username};
use crate::crypto;
use crate::entity::{api_key, request, request_item, session, user, watchlist};
use crate::error::{Error, Result};
use crate::model::{
    UserBulkChange, UserChange, UserCreate, UserDetail, UserImport, UserImportCandidate, UserListQuery,
    UserMediaDefaults, UserPage, UserPasswordChange, UserPreferences, UserProfileChange, UserQuotaStatus,
    UserType,
};
use crate::permissions;
use crate::service::{Identity, Users};

/// A person a request can be made for: id and display name, nothing a request manager who may
/// not manage users should be kept from seeing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestUser {
    pub id: i64,
    pub display_name: String,
}

/// Whether a user's name, email or linked account names contain the folded search text. The
/// search and each field are folded the same way (case and accents), so the match is the same
/// on SQLite and PostgreSQL.
fn user_matches(row: &user::Model, search: &str) -> bool {
    [
        Some(row.username.as_str()),
        row.email.as_deref(),
        row.display_name.as_deref(),
        row.plex_username.as_deref(),
        row.media_server_username.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|field| mediarr_core::text::fold(field).contains(search))
}

fn check_preferences(preferences: &UserPreferences) -> Result<()> {
    if !mediarr_core::ui::is_language_tag(&preferences.locale)
        || preferences.discover_region.len() > 2
        || preferences.original_language.len() > 100
    {
        return Err(Error::invalid("give the language and region as codes"));
    }
    for (media, quota) in &preferences.quotas {
        quota.check(media).map_err(Error::Invalid)?;
    }
    let notify = &preferences.notifications;
    for value in
        [&notify.discord_id, &notify.telegram_chat_id, &notify.pushover_user_key].into_iter().flatten()
    {
        if value.len() > 200 {
            return Err(Error::invalid("a notification address is at most 200 characters"));
        }
    }
    if let Some(email) = notify.email.as_deref().filter(|e| !e.is_empty()) {
        check_email(email)?;
    }
    Ok(())
}

impl Users {
    pub async fn list_users(&self, query: &UserListQuery) -> Result<UserPage> {
        let paging = Paging::new(query.page, if query.page_size == 0 { 25 } else { query.page_size })?;
        // A search folds case and accents, so an accented capital is found the same way on
        // SQLite and PostgreSQL: SQLite's lower() changes only A to Z, so matching names in the
        // database would miss them there. The match is made in Rust over every row; sorting by
        // request count likewise needs every user's count in hand. In both cases the rows are
        // ordered and the page taken in memory, otherwise the database orders and pages.
        let search = mediarr_core::text::fold(query.search.trim());
        if search.is_empty() && query.sort != "requests" {
            // A second key on the id keeps the order stable from page to page and the same on
            // both engines. `lastLogin` places users who never signed in last on both engines;
            // without a null ordering PostgreSQL sorts a missing time highest and SQLite lowest,
            // so the two disagree about who the option means to show first.
            let select = match query.sort.as_str() {
                "updated" => {
                    user::Entity::find().order_by_desc(user::Column::UpdatedAt).order_by_asc(user::Column::Id)
                }
                "name" => user::Entity::find().order_by_asc(user::Column::UsernameKey),
                "lastLogin" => user::Entity::find()
                    .order_by_with_nulls(user::Column::LastLoginAt, Order::Desc, NullOrdering::Last)
                    .order_by_asc(user::Column::Id),
                _ => user::Entity::find().order_by_asc(user::Column::Id),
            };
            let total = user::Entity::find().count(self.conn()).await?;
            let rows = select.offset(paging.offset()).limit(paging.page_size()).all(self.conn()).await?;
            let counts = self.request_counts_for(&rows.iter().map(|row| row.id).collect::<Vec<_>>()).await?;
            let records = rows
                .iter()
                .map(|row| Self::view_with(row, counts.get(&row.id).copied().unwrap_or(0)))
                .collect();
            return Ok(UserPage { page: paging.page(), page_size: paging.page_size(), total, records });
        }
        let mut rows = user::Entity::find().all(self.conn()).await?;
        if !search.is_empty() {
            rows.retain(|row| user_matches(row, &search));
        }
        let total = rows.len() as u64;
        // The request counts come from a single grouped query over the rows in hand, never one
        // count query per user.
        let counts = self.request_counts_for(&rows.iter().map(|row| row.id).collect::<Vec<_>>()).await?;
        rows.sort_by(|a, b| {
            let primary = match query.sort.as_str() {
                "requests" => {
                    counts.get(&b.id).copied().unwrap_or(0).cmp(&counts.get(&a.id).copied().unwrap_or(0))
                }
                "updated" => b.updated_at.cmp(&a.updated_at),
                "name" => {
                    mediarr_core::text::id_key(&a.username).cmp(&mediarr_core::text::id_key(&b.username))
                }
                // Most recent first; users who never signed in last.
                "lastLogin" => match (a.last_login_at, b.last_login_at) {
                    (Some(x), Some(y)) => y.cmp(&x),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
                _ => std::cmp::Ordering::Equal,
            };
            primary.then(a.id.cmp(&b.id))
        });
        let records = rows
            .iter()
            .skip(paging.offset() as usize)
            .take(paging.page_size() as usize)
            .map(|row| Self::view_with(row, counts.get(&row.id).copied().unwrap_or(0)))
            .collect();
        Ok(UserPage { page: paging.page(), page_size: paging.page_size(), total, records })
    }

    /// How many requests each of these users has made, in one grouped query; a user with no
    /// request is absent from the map. Used to fill the list without a separate count per user.
    async fn request_counts_for(&self, ids: &[i64]) -> Result<std::collections::HashMap<i64, u64>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        #[derive(FromQueryResult)]
        struct Row {
            requested_by: i64,
            count: i64,
        }
        let rows = request::Entity::find()
            .select_only()
            .column(request::Column::RequestedBy)
            .column_as(request::Column::Id.count(), "count")
            .filter(request::Column::RequestedBy.is_in(ids.iter().copied()))
            .group_by(request::Column::RequestedBy)
            .into_model::<Row>()
            .all(self.conn())
            .await?;
        Ok(rows.into_iter().map(|row| (row.requested_by, u64::try_from(row.count).unwrap_or(0))).collect())
    }

    pub async fn user_detail(&self, id: i64) -> Result<UserDetail> {
        let row = self.user_row(id).await?;
        Ok(UserDetail {
            user: self.view_of(&row).await?,
            preferences: Self::preferences_of(&row),
            quotas: self.quotas(&row).await?,
        })
    }

    fn announce_user(&self, row: &user::Model, action: Action) {
        self.core().events().publish("user", action, Some(row.id), &Self::view_with(row, 0));
    }

    /// Permissions `by` may give: an administrator any, someone who manages users only those
    /// they hold themselves, never `ADMIN`.
    fn grantable(by: &Identity, wanted: i64) -> Result<i64> {
        if wanted & !permissions::ALL != 0 {
            return Err(Error::invalid("unknown permissions"));
        }
        if by.has(permissions::ADMIN) {
            return Ok(wanted);
        }
        if wanted & permissions::ADMIN != 0 || wanted & !by.permissions() != 0 {
            return Err(Error::forbidden("you can only give permissions you hold yourself"));
        }
        Ok(wanted)
    }

    /// Whether `by` may change `target`: nobody but the owner changes the owner, and only
    /// administrators change administrators.
    fn may_manage(by: &Identity, target: &user::Model) -> Result<()> {
        if target.is_owner && !by.user.is_owner {
            return Err(Error::forbidden("only the owner can change the owner"));
        }
        if !target.is_owner && target.permissions & permissions::ADMIN != 0 && !by.has(permissions::ADMIN) {
            return Err(Error::forbidden("only administrators can change administrators"));
        }
        Ok(())
    }

    /// Whether `by` may give `target` a new way to sign in: a password, a changed sign-in name
    /// or email, or a linked account. Signing in that way grants the target's permissions, so a
    /// manager who is not an administrator may do it only to a user whose permissions do not
    /// exceed their own; otherwise it would hand them a permission `grantable` forbids them to
    /// hold or give. `what` names the action for the message ("set the password of").
    fn may_take_over(by: &Identity, target: &user::Model, what: &str) -> Result<()> {
        if by.id() != target.id && !by.has(permissions::ADMIN) && target.permissions & !by.permissions() != 0
        {
            return Err(Error::forbidden(format!("you can only {what} a user whose permissions you hold")));
        }
        Ok(())
    }

    /// Whether `by` may set `target`'s password; see [`Self::may_take_over`].
    fn may_set_password(by: &Identity, target: &user::Model) -> Result<()> {
        Self::may_take_over(by, target, "set the password of")
    }

    /// Permissions `by` may store on a user who currently holds `current`: an administrator any
    /// known set, otherwise a set that differs from `current` only in bits `by` holds. Unlike
    /// [`Self::grantable`] this checks only what changes, so a manager can still save a user who
    /// already holds permissions the manager lacks, as long as those are left untouched.
    fn grantable_change(by: &Identity, wanted: i64, current: i64) -> Result<i64> {
        if wanted & !permissions::ALL != 0 {
            return Err(Error::invalid("unknown permissions"));
        }
        if by.has(permissions::ADMIN) {
            return Ok(wanted);
        }
        if (wanted ^ current) & !by.permissions() != 0 {
            return Err(Error::forbidden("you can only change permissions you hold yourself"));
        }
        Ok(wanted)
    }

    /// Fails unless `by` may act on the user with `id` the way managing them demands: nobody
    /// but the owner touches the owner, and only administrators touch administrators. Guards
    /// unlinking an account and ending sessions, which a bare `MANAGE_USERS` holder could
    /// otherwise do to anyone, the owner included.
    pub async fn ensure_can_manage(&self, by: &Identity, id: i64) -> Result<()> {
        let row = self.user_row(id).await?;
        Self::may_manage(by, &row)
    }

    /// Fails unless `by` may give the user with `id` a way to sign in by linking an account.
    /// Signing in with a linked account yields that user's permissions, so the same rule as a
    /// password set applies: a manager who is not an administrator may do it only to a user
    /// whose permissions do not exceed their own.
    pub async fn ensure_can_take_over(&self, by: &Identity, id: i64) -> Result<()> {
        let row = self.user_row(id).await?;
        Self::may_manage(by, &row)?;
        Self::may_set_password(by, &row)
    }

    /// Whether an account other than `except` already holds the email with this key. Two
    /// accounts must never share an address: a password reset, Plex or single sign-on by email
    /// would otherwise act on whichever account the engine returned first.
    pub(crate) async fn email_in_use(&self, key: &str, except: Option<i64>) -> Result<bool> {
        let mut query = user::Entity::find().filter(user::Column::EmailKey.eq(key.to_string()));
        if let Some(id) = except {
            query = query.filter(user::Column::Id.ne(id));
        }
        Ok(query.one(self.conn()).await?.is_some())
    }

    /// Refuses request defaults whose quality profile, root folder or tag ids no title of that
    /// media type can have: every request a user with such a default made would then fail at
    /// placement. Only ids that differ from the stored defaults are checked, so a root folder or
    /// profile removed since does not keep the user from changing something else.
    async fn check_default_ids(
        &self,
        given: &std::collections::BTreeMap<String, UserMediaDefaults>,
        stored: &std::collections::BTreeMap<String, UserMediaDefaults>,
    ) -> Result<()> {
        for (media_type, want) in given {
            let had = stored.get(media_type).cloned().unwrap_or_default();
            let fresh = |pairs: [(Option<i64>, Option<i64>); 2]| -> Vec<i64> {
                pairs.into_iter().filter(|(new, old)| new != old).filter_map(|(new, _)| new).collect()
            };
            let profiles =
                fresh([(want.profile_id, had.profile_id), (want.four_k_profile_id, had.four_k_profile_id)]);
            let root_folders = fresh([
                (want.root_folder_id, had.root_folder_id),
                (want.four_k_root_folder_id, had.four_k_root_folder_id),
            ]);
            let tags: Vec<i64> = want.tags.iter().filter(|id| !had.tags.contains(id)).copied().collect();
            self.check_given(media_type, &profiles, &root_folders, &tags).await?;
        }
        Ok(())
    }

    pub async fn create_user(&self, input: UserCreate, by: &Identity) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        check_username(input.username.trim())?;
        let taken = user::Entity::find()
            .filter(user::Column::UsernameKey.eq(mediarr_core::text::id_key(&input.username)))
            .one(self.conn())
            .await?;
        if taken.is_some() {
            return Err(Error::conflict(format!("the user name {} is taken", input.username.trim())));
        }
        if let Some(email) = input.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            check_email(email)?;
            if self.email_in_use(&mediarr_core::text::id_key(email), None).await? {
                return Err(Error::conflict("another account already has this email address"));
            }
        }
        // A chosen permission set must be one the creator may grant; the installation's default,
        // configured by an administrator, is taken as it is when the creator makes no choice.
        let permissions = match input.permissions {
            Some(wanted) => Self::grantable(by, wanted)?,
            None => self.auth_settings().default_permissions,
        };
        let password_hash = match input.password.as_deref().filter(|p| !p.is_empty()) {
            Some(password) => {
                // A password lets its holder sign in with the new user's permissions, so a
                // manager who is not an administrator must not set one on a user whose default
                // permissions exceed their own.
                if !by.has(permissions::ADMIN) && permissions & !by.permissions() != 0 {
                    return Err(Error::forbidden(
                        "you can only set the password of a user whose permissions you hold",
                    ));
                }
                crypto::check_password(password)?;
                Some(crypto::hash_password(password)?)
            }
            None => None,
        };
        let row = self
            .insert_user(NewUser {
                username: input.username.trim().to_string(),
                email: input.email,
                display_name: input.display_name.filter(|n| !n.trim().is_empty()),
                user_type: UserType::Local,
                password_hash,
                permissions,
                // `grantable` has already decided the creator may grant these, administrator
                // included, so they are stored as asked rather than silently stripped.
                permissions_checked: true,
                // The creator typed this name; store it as given and let a clash answer 409,
                // rather than quietly create a second account under a changed name.
                exact_name: true,
                ..NewUser::default()
            })
            .await?;
        self.user_detail(row.id).await
    }

    pub async fn update_user(&self, id: i64, change: UserChange, by: &Identity) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        let row = self.user_row(id).await?;
        Self::may_manage(by, &row)?;
        let mut active: user::ActiveModel = row.clone().into();
        if let Some(name) = change.username.as_deref().map(str::trim) {
            check_username(name)?;
            let key = mediarr_core::text::id_key(name);
            if key != row.username_key {
                // The sign-in name is part of how a user signs in, so changing it follows the
                // same rule as a password set.
                Self::may_take_over(by, &row, "change the sign-in name of")?;
                let taken = user::Entity::find()
                    .filter(user::Column::UsernameKey.eq(key.clone()))
                    .one(self.conn())
                    .await?;
                if taken.is_some() {
                    return Err(Error::conflict(format!("the user name {name} is taken")));
                }
            }
            active.username = Set(name.to_string());
            active.username_key = Set(key);
        }
        if let Some(email) = change.email.as_deref().map(str::trim) {
            let key = (!email.is_empty()).then(|| mediarr_core::text::id_key(email));
            if key.as_deref() != row.email_key.as_deref() {
                // Changing the email address can lead to a takeover through a password reset,
                // so the same rule as a password set applies.
                Self::may_take_over(by, &row, "change the email of")?;
                if !email.is_empty() {
                    check_email(email)?;
                    if self.email_in_use(key.as_deref().unwrap_or_default(), Some(id)).await? {
                        return Err(Error::conflict("another account already has this email address"));
                    }
                }
            }
            active.email = Set((!email.is_empty()).then(|| email.to_string()));
            active.email_key = Set(key);
        }
        if let Some(name) = change.display_name {
            let name = name.trim();
            if name.chars().count() > 200 {
                return Err(Error::invalid("a display name is at most 200 characters"));
            }
            active.display_name = Set((!name.is_empty()).then(|| name.to_string()));
        }
        if let Some(wanted) = change.permissions {
            if id == by.id() && wanted != row.permissions && !row.is_owner {
                return Err(Error::forbidden("you cannot change your own permissions"));
            }
            if !row.is_owner {
                active.permissions = Set(Self::grantable_change(by, wanted, row.permissions)?);
            }
        }
        let mut forget = false;
        if let Some(disabled) = change.disabled {
            if disabled && (row.is_owner || id == by.id()) {
                return Err(Error::forbidden("the owner and you yourself cannot be disabled"));
            }
            active.disabled = Set(disabled);
            forget |= disabled;
        }
        if let Some(password) = change.password.as_deref().filter(|p| !p.is_empty()) {
            Self::may_set_password(by, &row)?;
            crypto::check_password(password)?;
            active.password_hash = Set(Some(crypto::hash_password(password)?));
            forget = true;
        }
        if let Some(preferences) = &change.preferences {
            check_preferences(preferences)?;
            self.check_default_ids(&preferences.defaults, &Self::preferences_of(&row).defaults).await?;
            active.settings = Set(serde_json::to_value(preferences).unwrap_or_default());
        }
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        if forget {
            self.forget(id, by.session.as_deref().filter(|_| id == by.id())).await?;
        }
        self.announce_user(&saved, Action::Updated);
        self.user_detail(id).await
    }

    pub async fn bulk_permissions(&self, change: UserBulkChange, by: &Identity) -> Result<Vec<i64>> {
        self.core().events().allow_change()?;
        let permissions = Self::grantable(by, change.permissions)?;
        let mut changed = Vec::new();
        for id in change.ids {
            let row = self.user_row(id).await?;
            if row.is_owner || id == by.id() {
                continue;
            }
            Self::may_manage(by, &row)?;
            let mut active: user::ActiveModel = row.into();
            active.permissions = Set(permissions);
            active.updated_at = Set(mediarr_db::now());
            let saved = active.update(self.conn()).await?;
            self.announce_user(&saved, Action::Updated);
            changed.push(id);
        }
        Ok(changed)
    }

    /// Removes a user with their sessions, keys and watchlist. Their requests and issues
    /// stay, named as a removed user.
    pub async fn delete_user(&self, id: i64, by: &Identity) -> Result<()> {
        self.core().events().allow_change()?;
        let row = self.user_row(id).await?;
        if row.is_owner || id == by.id() {
            return Err(Error::forbidden("the owner and you yourself cannot be removed"));
        }
        Self::may_manage(by, &row)?;
        self.inner
            .core
            .db()
            .write(|txn| async move {
                session::Entity::delete_many().filter(session::Column::UserId.eq(id)).exec(&*txn).await?;
                api_key::Entity::delete_many().filter(api_key::Column::UserId.eq(id)).exec(&*txn).await?;
                watchlist::Entity::delete_many().filter(watchlist::Column::UserId.eq(id)).exec(&*txn).await?;
                user::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.forget(id, None).await?;
        self.core().events().deleted("user", id);
        Ok(())
    }

    /// A user changing their own name, email and settings.
    pub async fn update_profile(&self, me: &Identity, change: UserProfileChange) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        check_preferences(&change.preferences)?;
        let row = self.user_row(me.id()).await?;
        let stored = Self::preferences_of(&row);
        let mut preferences = change.preferences;
        // Quotas are set by those who manage users, not by the user.
        if !me.has(permissions::MANAGE_USERS) {
            preferences.quotas = stored.quotas;
        }
        // Request defaults (profile, root folder, tags) decide where a request goes, the same
        // choice the advanced-request permission guards per request, so only a user who may make
        // that choice may set their own defaults; the rest keep whatever was stored for them.
        let stored_defaults = stored.defaults.clone();
        if !me.has_any(&[permissions::REQUEST_ADVANCED, permissions::MANAGE_REQUESTS]) {
            preferences.defaults = stored.defaults;
        }
        // A chosen default must name a real quality profile, root folder and tags of its media
        // type; only ids that changed from the stored ones are checked.
        self.check_default_ids(&preferences.defaults, &stored_defaults).await?;
        let stored_email_key = row.email_key.clone();
        let mut active: user::ActiveModel = row.into();
        if let Some(name) = change.display_name {
            let name = name.trim();
            if name.chars().count() > 200 {
                return Err(Error::invalid("a display name is at most 200 characters"));
            }
            active.display_name = Set((!name.is_empty()).then(|| name.to_string()));
        }
        if let Some(email) = change.email.as_deref().map(str::trim) {
            let key = (!email.is_empty()).then(|| mediarr_core::text::id_key(email));
            if key.as_deref() != stored_email_key.as_deref() && !email.is_empty() {
                check_email(email)?;
                // Two accounts must never share an address; one must not take another's.
                if self.email_in_use(key.as_deref().unwrap_or_default(), Some(me.id())).await? {
                    return Err(Error::conflict("another account already has this email address"));
                }
            }
            active.email = Set((!email.is_empty()).then(|| email.to_string()));
            active.email_key = Set(key);
        }
        active.settings = Set(serde_json::to_value(&preferences).unwrap_or_default());
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        self.announce_user(&saved, Action::Updated);
        self.user_detail(saved.id).await
    }

    /// A user changing their own password; the present one is needed when there is one.
    pub async fn change_password(&self, me: &Identity, change: UserPasswordChange) -> Result<()> {
        self.core().events().allow_change()?;
        let row = self.user_row(me.id()).await?;
        if let Some(hash) = &row.password_hash {
            let current = change.current.as_deref().unwrap_or_default();
            if !crypto::verify_password(current, hash) {
                return Err(Error::forbidden("the present password is wrong"));
            }
        }
        crypto::check_password(&change.password)?;
        let mut active: user::ActiveModel = row.into();
        active.password_hash = Set(Some(crypto::hash_password(&change.password)?));
        active.updated_at = Set(mediarr_db::now());
        active.update(self.conn()).await?;
        self.forget(me.id(), me.session.as_deref()).await
    }

    /// How much a request counts against a quota: a film or an artist 1, a series or an
    /// artist its seasons or albums.
    pub(crate) async fn quota_used(&self, user_id: i64, media_type: &str, days: u32) -> Result<u32> {
        let since = Utc::now() - chrono::Duration::days(i64::from(days));
        let rows = request::Entity::find()
            .filter(request::Column::RequestedBy.eq(user_id))
            .filter(request::Column::MediaType.eq(media_type))
            .filter(request::Column::CreatedAt.gte(since))
            .filter(request::Column::Status.ne("declined"))
            .all(self.conn())
            .await?;
        let mut used = 0u32;
        for row in rows {
            let items = request_item::Entity::find()
                .filter(request_item::Column::RequestId.eq(row.id))
                .count(self.conn())
                .await?;
            used = used.saturating_add(u32::try_from(std::cmp::Ord::max(items, 1)).unwrap_or(u32::MAX));
        }
        Ok(used)
    }

    /// Every quota of a user, with how much of it is used.
    pub async fn quotas(&self, row: &user::Model) -> Result<Vec<UserQuotaStatus>> {
        let settings = self.request_settings();
        let preferences = Self::preferences_of(row);
        let unrestricted = row.is_owner || permissions::has(row.permissions, permissions::ADMIN);
        let mut out = Vec::new();
        for (media, defaults) in &settings.media {
            let (limit, own) = match preferences.quotas.get(media) {
                Some(own) => (*own, true),
                None => (defaults.quota, false),
            };
            let used = if limit.limit > 0 { self.quota_used(row.id, media, limit.days).await? } else { 0 };
            let active = limit.limit > 0 && !unrestricted;
            out.push(UserQuotaStatus {
                media_type: media.clone(),
                limit: if active { limit.limit } else { 0 },
                days: limit.days,
                used,
                remaining: active.then(|| limit.limit.saturating_sub(used)),
                restricted: active && used >= limit.limit,
                own,
            });
        }
        Ok(out)
    }

    /// Everyone, by display name, for the dialogs that request a title for another person. No
    /// paging and no account details: a request manager reaches this without being allowed to
    /// manage users.
    pub async fn request_users(&self) -> Result<Vec<RequestUser>> {
        let rows = user::Entity::find().all(self.conn()).await?;
        let mut users: Vec<RequestUser> = rows
            .iter()
            .map(|row| RequestUser { id: row.id, display_name: Self::display_name(row) })
            .collect();
        users.sort_by(|a, b| {
            mediarr_core::text::order_key(&a.display_name)
                .cmp(&mediarr_core::text::order_key(&b.display_name))
                .then(a.id.cmp(&b.id))
        });
        Ok(users)
    }

    /// The accounts of a media server, with the users they already are.
    pub async fn import_candidates(&self, server_id: i64) -> Result<Vec<UserImportCandidate>> {
        let servers = self.servers()?;
        let server = servers.get(server_id).await?;
        let accounts = servers.accounts(server_id).await?;
        let users = user::Entity::find().all(self.conn()).await?;
        Ok(accounts
            .into_iter()
            .map(|account| {
                let existing = users.iter().find(|row| match server.kind {
                    MediaServerKind::Plex => row.plex_id.as_deref() == Some(account.external_id.as_str()),
                    kind => {
                        row.media_server_kind.as_deref() == Some(kind.as_str())
                            && row.media_server_user_id.as_deref() == Some(account.external_id.as_str())
                    }
                });
                UserImportCandidate {
                    user_id: existing.map(|row| row.id),
                    external_id: account.external_id,
                    name: account.name,
                    email: account.email,
                    // The media server's own picture address is not sent to the browser, which
                    // may not reach the server and whose content rules block the outside address.
                    // An account that is already a user shows that user's proxied picture; one
                    // that is not yet a user shows an icon through the page's fallback.
                    avatar: existing.and_then(Self::picture_of),
                    is_admin: account.is_admin,
                }
            })
            .collect())
    }

    /// Makes users of the chosen accounts of a media server, with the default permissions.
    pub async fn import_users(&self, input: UserImport) -> Result<Vec<i64>> {
        self.core().events().allow_change()?;
        let servers = self.servers()?;
        let server = servers.get(input.server_id).await?;
        let accounts = servers.accounts(input.server_id).await?;
        let candidates = self.import_candidates(input.server_id).await?;
        let permissions = self.auth_settings().default_permissions;
        let mut made = Vec::new();
        for account in accounts {
            if !input.external_ids.is_empty() && !input.external_ids.contains(&account.external_id) {
                continue;
            }
            if candidates.iter().any(|c| c.external_id == account.external_id && c.user_id.is_some()) {
                continue;
            }
            let row = match server.kind {
                MediaServerKind::Plex => {
                    self.insert_user(NewUser {
                        username: account.name.clone(),
                        email: account.email.clone(),
                        avatar: account.avatar.clone(),
                        user_type: UserType::Plex,
                        plex: Some((account.external_id.clone(), account.name.clone(), String::new())),
                        permissions,
                        ..NewUser::default()
                    })
                    .await?
                }
                kind => self.insert_media_server_user(kind, &account, permissions, false).await?,
            };
            // A Plex user imported here has no token of their own until they sign in.
            if server.kind == MediaServerKind::Plex {
                let mut active: user::ActiveModel = row.clone().into();
                active.plex_token = Set(None);
                active.update(self.conn()).await?;
            }
            made.push(row.id);
        }
        Ok(made)
    }
}
