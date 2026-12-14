//! Storing remote path mappings, checked as upstream checks them
//! (`RemotePathMappingService.ValidateMapping`): a host, a remote path that is not empty, a
//! local path that is a full path and exists here, and no second mapping of the same remote
//! path on the same host.

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder};
use mediarr_fs::Fs;

use crate::entity::remote_path_mapping as row;
use crate::error::{Error, Result};
use crate::paths::{self, Remap, RemotePathMapping};

/// A mapping as it is added or changed.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemotePathMappingInput {
    /// The host exactly as it is given in the download client's settings.
    pub host: String,
    /// The folder as the download client names it.
    pub remote_path: String,
    /// The same folder as this machine names it. It must exist.
    pub local_path: String,
}

fn view(model: row::Model) -> RemotePathMapping {
    RemotePathMapping {
        id: model.id,
        host: model.host,
        remote_path: model.remote_path,
        local_path: model.local_path,
    }
}

#[derive(Debug, Clone)]
pub struct Mappings {
    db: Db,
    fs: Fs,
}

impl Mappings {
    pub fn new(db: Db, fs: Fs) -> Self {
        Self { db, fs }
    }

    pub async fn all(&self) -> Result<Vec<RemotePathMapping>> {
        let rows = row::Entity::find()
            .order_by_asc(row::Column::Host)
            .order_by_asc(row::Column::Id)
            .all(self.db.conn())
            .await?;
        Ok(rows.into_iter().map(view).collect())
    }

    /// The mappings as they are now, for a piece of work.
    pub async fn remap(&self) -> Result<Remap> {
        Ok(Remap::new(self.all().await?))
    }

    pub async fn get(&self, id: i64) -> Result<RemotePathMapping> {
        row::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(view)
            .ok_or_else(|| Error::not_found(format!("remote path mapping {id}")))
    }

    async fn check(
        &self,
        input: &RemotePathMappingInput,
        except: Option<i64>,
    ) -> Result<RemotePathMappingInput> {
        let host = mediarr_core::text::required("the host of a remote path mapping", &input.host, 255)?;
        if input.remote_path.starts_with(' ') {
            return Err(Error::invalid("the remote path must not start with a space"));
        }
        let remote = input.remote_path.trim();
        if remote.is_empty() || paths::kind(remote) == paths::PathKind::Unknown {
            return Err(Error::invalid(
                "the remote path must be a full path, as the download client names it",
            ));
        }
        let local = input.local_path.trim();
        if local.is_empty() || !paths::is_local(local) {
            return Err(Error::invalid("the local path must be a full path on this machine"));
        }
        if paths::parent(local).is_none() {
            return Err(Error::invalid("the local path cannot be the root of the file system"));
        }
        if !self.fs.exists(std::path::Path::new(local)).await {
            return Err(Error::invalid(format!("the local path {local} does not exist on this machine")));
        }
        let remote = paths::as_folder(remote);
        let local = paths::as_folder(local);
        let others = self.all().await?;
        if others.iter().any(|m| {
            Some(m.id) != except && m.host.eq_ignore_ascii_case(&host) && paths::same(&m.remote_path, &remote)
        }) {
            return Err(Error::Conflict(format!("{remote} on {host} is already mapped")));
        }
        Ok(RemotePathMappingInput { host, remote_path: remote, local_path: local })
    }

    pub async fn add(&self, input: &RemotePathMappingInput) -> Result<RemotePathMapping> {
        let input = self.check(input, None).await?;
        let model = row::ActiveModel {
            host: Set(input.host),
            remote_path: Set(input.remote_path),
            local_path: Set(input.local_path),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await?;
        Ok(view(model))
    }

    pub async fn update(&self, id: i64, input: &RemotePathMappingInput) -> Result<RemotePathMapping> {
        let existing = row::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("remote path mapping {id}")))?;
        let input = self.check(input, Some(id)).await?;
        let mut active: row::ActiveModel = existing.into();
        active.host = Set(input.host);
        active.remote_path = Set(input.remote_path);
        active.local_path = Set(input.local_path);
        Ok(view(active.update(self.db.conn()).await?))
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        let gone = row::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        if gone.rows_affected == 0 {
            return Err(Error::not_found(format!("remote path mapping {id}")));
        }
        Ok(())
    }
}
