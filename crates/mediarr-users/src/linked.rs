//! Accounts linked to a user (Plex, Jellyfin, Emby), Jellyfin Quick Connect, password resets
//! by email, and the pictures of media server accounts.

use chrono::Utc;
use mediarr_core::events::Action;
use mediarr_core::tokens::TokenCipher;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use mediarr_mediaservers::model::MediaServerKind;

use crate::auth::{ClientInfo, PIN_LIFETIME, SignedIn};
use crate::crypto;
use crate::entity::{password_reset, user};
use crate::error::{Error, Result};
use crate::model::{
    AuthQuickConnect, AuthQuickConnectLogin, AuthQuickConnectState, PasswordReset, UserDetail,
    UserLinkMediaServer, UserLinkPlex, UserLinkPlexResult, UserType,
};
use crate::service::Users;

/// How long the link of a password reset works.
const RESET_HOURS: i64 = 24;

impl Users {
    // ---- Quick Connect ----

    /// Starts a Quick Connect sign-in with the Jellyfin server set up here.
    pub async fn quick_connect_start(&self, client: &ClientInfo) -> Result<AuthQuickConnect> {
        self.throttled(client.address)?;
        let jellyfin = self.media_server_login_client(MediaServerKind::Jellyfin).await?;
        let (code, secret) = jellyfin.quick_connect_initiate().await?;
        Ok(AuthQuickConnect { code, secret })
    }

    /// Starts a Quick Connect sign-in for linking a Jellyfin account to someone signed in:
    /// Jellyfin sign-in need not be on.
    pub async fn quick_connect_link_start(&self, client: &ClientInfo) -> Result<AuthQuickConnect> {
        self.throttled(client.address)?;
        let (code, secret) = self.quick_connect_client().await?.quick_connect_initiate().await?;
        Ok(AuthQuickConnect { code, secret })
    }

    /// Whether the code of a Quick Connect sign-in was entered on the server yet.
    pub async fn quick_connect_state(&self, secret: &str) -> Result<AuthQuickConnectState> {
        let secret = Self::secret(secret)?;
        let jellyfin = self.quick_connect_client().await?;
        Ok(AuthQuickConnectState { authenticated: jellyfin.quick_connect_check(secret).await? })
    }

    /// Signs in with the account of a Quick Connect sign-in that was accepted.
    pub async fn login_quick_connect(
        &self,
        input: AuthQuickConnectLogin,
        client: &ClientInfo,
    ) -> Result<SignedIn> {
        self.throttled(client.address)?;
        let secret = Self::secret(&input.secret)?;
        let jellyfin = self.media_server_login_client(MediaServerKind::Jellyfin).await?;
        let signed = match jellyfin.quick_connect_authenticate(secret).await {
            Ok(signed) => signed,
            Err(mediarr_mediaservers::Error::Authentication { .. }) => {
                self.failed(client.address);
                return Err(Error::Unauthorized("the Quick Connect code was not accepted".into()));
            }
            Err(error) => return Err(error.into()),
        };
        self.media_server_session(MediaServerKind::Jellyfin, signed.account, input.remember, client).await
    }

    fn secret(secret: &str) -> Result<&str> {
        let secret = secret.trim();
        if secret.is_empty() || secret.len() > 200 || !secret.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::invalid("not a Quick Connect secret"));
        }
        Ok(secret)
    }

    /// The Jellyfin server, for Quick Connect whether or not signing in with it is on (linking
    /// an account uses it too).
    async fn quick_connect_client(&self) -> Result<mediarr_mediaservers::jellyfin::Jellyfin> {
        self.media_server_client(MediaServerKind::Jellyfin).await
    }

    async fn media_server_client(
        &self,
        kind: MediaServerKind,
    ) -> Result<mediarr_mediaservers::jellyfin::Jellyfin> {
        let servers = self.servers()?;
        let Some(server) = servers.first_of_kind(kind).await? else {
            return Err(Error::forbidden(format!("no {} server is set up", kind.label())));
        };
        Ok(servers.jellyfin_of(&server)?)
    }

    // ---- linking ----

    /// Links an account of the Jellyfin or Emby server to a user, checked with its password.
    pub async fn link_media_server(
        &self,
        user_id: i64,
        kind: MediaServerKind,
        input: UserLinkMediaServer,
        client: &ClientInfo,
    ) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        self.throttled(client.address)?;
        if kind == MediaServerKind::Plex {
            return Err(Error::invalid("Plex accounts are linked with a Plex sign-in"));
        }
        let server = self.media_server_client(kind).await?;
        let signed = match server.authenticate(input.username.trim(), &input.password).await {
            Ok(signed) => signed,
            Err(mediarr_mediaservers::Error::Authentication { .. }) => {
                self.failed(client.address);
                return Err(Error::Unauthorized("the user name or password is wrong".into()));
            }
            Err(error) => return Err(error.into()),
        };
        self.succeeded(client.address);
        self.link_account(user_id, kind, signed.account).await
    }

    /// Links the Jellyfin account of a Quick Connect sign-in that was accepted.
    pub async fn link_quick_connect(&self, user_id: i64, secret: &str) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        let secret = Self::secret(secret)?;
        let jellyfin = self.quick_connect_client().await?;
        let signed = jellyfin.quick_connect_authenticate(secret).await?;
        self.link_account(user_id, MediaServerKind::Jellyfin, signed.account).await
    }

    async fn link_account(
        &self,
        user_id: i64,
        kind: MediaServerKind,
        account: mediarr_mediaservers::model::MediaServerAccount,
    ) -> Result<UserDetail> {
        let row = self.user_row(user_id).await?;
        let taken = user::Entity::find()
            .filter(user::Column::MediaServerKind.eq(kind.as_str()))
            .filter(user::Column::MediaServerUserId.eq(account.external_id.clone()))
            .filter(user::Column::Id.ne(user_id))
            .one(self.conn())
            .await?;
        if let Some(other) = taken {
            return Err(Error::conflict(format!(
                "the {} account {} is already linked to {}",
                kind.label(),
                account.name,
                other.username
            )));
        }
        if row.media_server_kind.as_deref().is_some_and(|k| k != kind.as_str()) {
            return Err(Error::conflict("another media server account is linked; unlink it first"));
        }
        let mut active: user::ActiveModel = row.into();
        active.media_server_kind = Set(Some(kind.as_str().to_string()));
        active.media_server_user_id = Set(Some(account.external_id.clone()));
        active.media_server_username = Set(Some(account.name.clone()));
        if account.avatar.is_some() {
            active.avatar = Set(account.avatar.clone());
        }
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        self.linked_changed(&saved);
        self.user_detail(saved.id).await
    }

    /// Unlinks the Jellyfin or Emby account of a user. A user who signs in only with it keeps
    /// it: they would have no way in.
    pub async fn unlink_media_server(&self, user_id: i64) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        let row = self.user_row(user_id).await?;
        if row.media_server_user_id.is_none() {
            return Err(Error::not_found("a linked Jellyfin or Emby account"));
        }
        let only_way = row.password_hash.is_none() && row.plex_id.is_none();
        if only_way {
            return Err(Error::conflict("set a password first: this account is the only way to sign in"));
        }
        let mut active: user::ActiveModel = row.clone().into();
        active.media_server_kind = Set(None);
        active.media_server_user_id = Set(None);
        active.media_server_username = Set(None);
        if matches!(row.user_type.as_str(), "jellyfin" | "emby") {
            active.user_type = Set(if row.plex_id.is_some() { UserType::Plex } else { UserType::Local }
                .as_str()
                .to_string());
        }
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        self.linked_changed(&saved);
        self.user_detail(saved.id).await
    }

    /// Links the Plex account that claimed a PIN; nothing while it is not claimed yet.
    pub async fn link_plex(&self, user_id: i64, input: UserLinkPlex) -> Result<UserLinkPlexResult> {
        self.core().events().allow_change()?;
        let known = {
            let pins = self.inner.pins.lock().unwrap_or_else(|e| e.into_inner());
            pins.get(&input.pin_id).is_some_and(|at| at.elapsed() < PIN_LIFETIME)
        };
        if !known {
            return Err(Error::Unauthorized("the Plex sign-in has expired; start again".into()));
        }
        let plex_tv = self.servers()?.plex_tv()?;
        let Some(token) = plex_tv.check_pin(input.pin_id).await? else {
            return Ok(UserLinkPlexResult { linked: false, user: None });
        };
        self.inner.pins.lock().unwrap_or_else(|e| e.into_inner()).remove(&input.pin_id);
        let account = plex_tv.account(&token).await?;
        let row = self.user_row(user_id).await?;
        let taken = user::Entity::find()
            .filter(user::Column::PlexId.eq(account.external_id.clone()))
            .filter(user::Column::Id.ne(user_id))
            .one(self.conn())
            .await?;
        if let Some(other) = taken {
            return Err(Error::conflict(format!(
                "the Plex account {} is already linked to {}",
                account.name, other.username
            )));
        }
        let mut active: user::ActiveModel = row.into();
        active.plex_id = Set(Some(account.external_id.clone()));
        active.plex_username = Set(Some(account.name.clone()));
        active.plex_token = Set(Some(self.core().tokens().seal(&token).await?));
        if account.avatar.is_some() {
            active.avatar = Set(account.avatar.clone());
        }
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        self.linked_changed(&saved);
        Ok(UserLinkPlexResult { linked: true, user: Some(self.user_detail(saved.id).await?) })
    }

    /// Unlinks the Plex account of a user, unless it is their only way in.
    pub async fn unlink_plex(&self, user_id: i64) -> Result<UserDetail> {
        self.core().events().allow_change()?;
        let row = self.user_row(user_id).await?;
        if row.plex_id.is_none() {
            return Err(Error::not_found("a linked Plex account"));
        }
        if row.is_owner && row.user_type == UserType::Plex.as_str() {
            return Err(Error::conflict(
                "the owner's Plex account stays linked: it is how Plex servers are reached",
            ));
        }
        if row.password_hash.is_none() && row.media_server_user_id.is_none() {
            return Err(Error::conflict("set a password first: this account is the only way to sign in"));
        }
        let mut active: user::ActiveModel = row.clone().into();
        active.plex_id = Set(None);
        active.plex_username = Set(None);
        active.plex_token = Set(None);
        if row.user_type == UserType::Plex.as_str() {
            active.user_type = Set(match row.media_server_kind.as_deref() {
                Some("jellyfin") => UserType::Jellyfin.as_str().to_string(),
                Some("emby") => UserType::Emby.as_str().to_string(),
                _ => UserType::Local.as_str().to_string(),
            });
        }
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        self.linked_changed(&saved);
        self.user_detail(saved.id).await
    }

    fn linked_changed(&self, row: &user::Model) {
        self.core().events().publish("user", Action::Updated, Some(row.id), &Self::view_with(row, 0));
    }

    /// The Plex token of a user, decrypted; none when they have none.
    pub async fn plex_token(&self, row: &user::Model) -> Result<Option<String>> {
        let Some(stored) = row.plex_token.as_deref().filter(|t| !t.is_empty()) else { return Ok(None) };
        Ok(Some(self.core().tokens().open(stored).await?))
    }

    /// Encrypts the Plex tokens of users that were stored before tokens were encrypted, in
    /// one write. Says how many were.
    pub async fn seal_stored_plex_tokens(&self) -> Result<usize> {
        let rows =
            user::Entity::find().filter(user::Column::PlexToken.is_not_null()).all(self.conn()).await?;
        let mut sealed: Vec<(i64, String)> = Vec::new();
        for row in rows {
            let Some(stored) = row.plex_token.as_deref() else { continue };
            if stored.is_empty() || TokenCipher::is_sealed(stored) {
                continue;
            }
            sealed.push((row.id, self.core().tokens().seal(stored).await?));
        }
        if sealed.is_empty() {
            return Ok(0);
        }
        let count = sealed.len();
        self.core()
            .db()
            .write(|txn| {
                let sealed = sealed.clone();
                async move {
                    for (id, token) in sealed {
                        user::Entity::update_many()
                            .col_expr(user::Column::PlexToken, Expr::value(Some(token)))
                            .filter(user::Column::Id.eq(id))
                            .exec(&*txn)
                            .await?;
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        Ok(count)
    }

    /// Upstream's Plex Refresh Token job: pings plex.tv with the token of every user that has
    /// one, so that tokens in use do not lapse. Gives how many answered, and the users whose
    /// tokens did not.
    pub async fn refresh_plex_tokens(&self) -> Result<(u64, Vec<String>)> {
        let rows =
            user::Entity::find().filter(user::Column::PlexToken.is_not_null()).all(self.conn()).await?;
        let plex_tv = self.servers()?.plex_tv()?;
        let mut good = 0u64;
        let mut failed = Vec::new();
        for row in rows {
            let token = match self.plex_token(&row).await {
                Ok(Some(token)) => token,
                Ok(None) => continue,
                Err(error) => {
                    failed.push(format!("{}: {error}", row.username));
                    continue;
                }
            };
            match plex_tv.ping(&token).await {
                Ok(()) => good += 1,
                Err(error) => {
                    tracing::warn!(user = %row.username, %error, "a Plex token could not be refreshed");
                    failed.push(format!("{}: {error}", row.username));
                }
            }
        }
        Ok((good, failed))
    }

    // ---- password resets ----

    /// Makes a password reset for the user with this email, if there is one who can sign in.
    /// Whoever asks learns nothing either way: the answer to them is the same.
    pub async fn start_password_reset(
        &self,
        email: &str,
        client: &ClientInfo,
    ) -> Result<Option<PasswordReset>> {
        self.throttled(client.address)?;
        // Every request counts against the address, so that mail cannot be sent in bulk.
        self.failed(client.address);
        let email = email.trim();
        if email.is_empty() || email.len() > 320 || !email.contains('@') {
            return Ok(None);
        }
        let key = crate::auth::username_key(email);
        let mut rows =
            user::Entity::find().filter(user::Column::EmailKey.eq(key)).all(self.conn()).await?;
        // With a duplicate address (from a database that predates uniqueness) do nothing rather
        // than reset whichever account came first; the answer stays the same either way.
        if rows.len() != 1 {
            return Ok(None);
        }
        let row = rows.swap_remove(0);
        if row.disabled {
            return Ok(None);
        }
        let Some(address) = row.email.clone() else { return Ok(None) };
        password_reset::Entity::delete_many()
            .filter(password_reset::Column::UserId.eq(row.id))
            .exec(self.conn())
            .await?;
        let token = crypto::token(32)?;
        let now = mediarr_db::now();
        password_reset::ActiveModel {
            user_id: Set(row.id),
            token_digest: Set(crypto::digest(&token)),
            expires_at: Set(now + chrono::Duration::hours(RESET_HOURS)),
            created_at: Set(now),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        Ok(Some(PasswordReset { email: address, username: row.username, token }))
    }

    /// Sets a new password with the secret of a reset link, and ends every session of the
    /// user.
    pub async fn finish_password_reset(
        &self,
        token: &str,
        password: &str,
        client: &ClientInfo,
    ) -> Result<()> {
        self.throttled(client.address)?;
        let digest = crypto::digest(token.trim());
        let found = password_reset::Entity::find()
            .filter(password_reset::Column::TokenDigest.eq(digest))
            .one(self.conn())
            .await?;
        let Some(reset) = found.filter(|r| r.expires_at > Utc::now()) else {
            self.failed(client.address);
            return Err(Error::Unauthorized("the reset link is not valid or has expired".into()));
        };
        crypto::check_password(password)?;
        let row = Self::usable(self.user_row(reset.user_id).await?)?;
        let mut active: user::ActiveModel = row.into();
        active.password_hash = Set(Some(crypto::hash_password(password)?));
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.conn()).await?;
        password_reset::Entity::delete_many()
            .filter(password_reset::Column::UserId.eq(saved.id))
            .exec(self.conn())
            .await?;
        self.succeeded(client.address);
        self.forget(saved.id, None).await
    }

    /// Removes the resets whose links have expired.
    pub async fn prune_password_resets(&self) -> Result<u64> {
        let deleted = password_reset::Entity::delete_many()
            .filter(password_reset::Column::ExpiresAt.lt(Utc::now()))
            .exec(self.conn())
            .await?;
        Ok(deleted.rows_affected)
    }

    // ---- pictures ----

    /// The picture of a Jellyfin or Emby account, read from the server for browsers that
    /// cannot reach it. Only accounts of users here are shown.
    pub async fn media_server_avatar(&self, external_id: &str) -> Result<(String, Vec<u8>)> {
        let row = user::Entity::find()
            .filter(user::Column::MediaServerUserId.eq(external_id))
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found("a user with this media server account"))?;
        let kind = match row.media_server_kind.as_deref() {
            Some("emby") => MediaServerKind::Emby,
            _ => MediaServerKind::Jellyfin,
        };
        let server = self.media_server_client(kind).await?;
        Ok(server.avatar(external_id).await?)
    }

    /// A user of the Jellyfin or Emby server by the id it has there (upstream's
    /// `GET /user/jellyfin/:jellyfinUserId`).
    pub async fn user_by_media_server_id(&self, external_id: &str) -> Result<UserDetail> {
        let row = user::Entity::find()
            .filter(user::Column::MediaServerUserId.eq(external_id))
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found("a user with this media server account"))?;
        self.user_detail(row.id).await
    }
}
