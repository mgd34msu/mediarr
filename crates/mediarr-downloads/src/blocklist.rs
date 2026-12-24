//! Releases that are not to be grabbed again: those whose download failed, and those a
//! person blocked when removing them from the queue.
//!
//! A torrent is the same release when its info hash is the same; without a hash, when its
//! title and indexer are, and its size and publication within reason. An NZB is the same
//! when its title and indexer are and its size and publication are close (upstream
//! `ReleaseComparer`).

use chrono::{DateTime, Utc};
use mediarr_core::paging::{Page, Paging};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
};

use crate::entity::blocklist as row;
use crate::error::{Error, Result};
use crate::model::{Protocol, Release};

/// One blocked release.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlocklistItem {
    pub id: i64,
    #[schema(required = true)]
    pub media_type: Option<String>,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    /// The name of the title, when it is still in the library.
    #[schema(required = true)]
    pub title_name: Option<String>,
    #[schema(required = true)]
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub source_title: String,
    #[schema(required = true)]
    pub quality: Option<String>,
    pub languages: Vec<String>,
    #[schema(required = true)]
    pub size: Option<i64>,
    pub protocol: Protocol,
    #[schema(required = true)]
    pub indexer: Option<String>,
    pub indexer_flags: Vec<String>,
    #[schema(required = true)]
    pub published_at: Option<DateTime<Utc>>,
    pub blocked_at: DateTime<Utc>,
    /// Why it was blocked.
    #[schema(required = true)]
    pub message: Option<String>,
    #[schema(required = true)]
    pub torrent_info_hash: Option<String>,
    #[schema(required = true)]
    pub download_client: Option<String>,
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

fn ids(value: &serde_json::Value) -> Vec<i64> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

fn view(model: row::Model, title_name: Option<String>) -> BlocklistItem {
    BlocklistItem {
        id: model.id,
        media_type: model.media_type,
        title_id: model.title_id,
        title_name,
        version_id: model.version_id,
        item_ids: ids(&model.item_ids),
        source_title: model.source_title,
        quality: model.quality,
        languages: strings(&model.languages),
        size: model.size,
        protocol: Protocol::parse(&model.protocol).unwrap_or(Protocol::Usenet),
        indexer: model.indexer,
        indexer_flags: strings(&model.indexer_flags),
        published_at: model.published_at,
        blocked_at: model.blocked_at,
        message: model.message,
        torrent_info_hash: model.torrent_info_hash,
        download_client: model.download_client,
    }
}

/// What a blocklist entry is made from.
#[derive(Debug, Clone)]
pub struct Block<'a> {
    pub release: &'a Release,
    pub media_type: Option<&'a str>,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: &'a [i64],
    pub message: &'a str,
    pub info_hash: Option<&'a str>,
    pub download_client: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct Blocklist {
    db: Db,
}

/// Whether two sizes are the same release's, give or take what indexers round.
fn close_size(a: Option<i64>, b: Option<i64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if a > 0 && b > 0 => (a - b).abs() <= (a.max(b) / 100).max(1024 * 1024),
        _ => true,
    }
}

fn close_time(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).num_minutes().abs() <= 2 * 60,
        _ => true,
    }
}

impl Blocklist {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn add(&self, block: Block<'_>) -> Result<i64> {
        let release = block.release;
        let hash = block
            .info_hash
            .map(str::to_string)
            .or_else(|| release.info_hash.clone())
            .map(|h| h.to_uppercase());
        let model = row::ActiveModel {
            media_type: Set(block.media_type.map(str::to_string)),
            title_id: Set(block.title_id),
            version_id: Set(block.version_id),
            item_ids: Set(serde_json::json!(block.item_ids)),
            source_title: Set(release.title.clone()),
            quality: Set(release.quality.clone()),
            languages: Set(serde_json::json!(release.languages)),
            size: Set(release.size),
            protocol: Set(release.protocol.as_str().into()),
            indexer: Set(release.indexer.clone()),
            indexer_flags: Set(serde_json::json!(release.indexer_flags)),
            published_at: Set(release.published_at),
            blocked_at: Set(mediarr_db::now()),
            message: Set(Some(block.message.to_string()).filter(|m| !m.is_empty())),
            torrent_info_hash: Set(hash),
            download_client: Set(block.download_client.map(str::to_string)),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await?;
        Ok(model.id)
    }

    /// Whether `release` is blocked for the title `title_id` (or for releases without a title).
    pub async fn is_blocked(&self, title_id: Option<i64>, release: &Release) -> Result<bool> {
        let mut query = row::Entity::find();
        query = match title_id {
            Some(id) => query.filter(row::Column::TitleId.eq(id)),
            None => query.filter(row::Column::TitleId.is_null()),
        };
        if release.protocol == Protocol::Torrent
            && let Some(hash) = release.info_hash.as_deref().filter(|h| !h.is_empty())
        {
            let found = query
                .clone()
                .filter(row::Column::TorrentInfoHash.eq(hash.to_uppercase()))
                .count(self.db.conn())
                .await?;
            if found > 0 {
                return Ok(true);
            }
            // The other applications do not give the hash over their API, so an entry taken over
            // from there has none. It is compared by what it does say.
            query = query.filter(row::Column::TorrentInfoHash.is_null());
        }
        let candidates = query
            .filter(row::Column::SourceTitle.eq(release.title.clone()))
            .filter(row::Column::Protocol.eq(release.protocol.as_str()))
            .all(self.db.conn())
            .await?;
        Ok(candidates.iter().any(|b| {
            let same_indexer = match (&b.indexer, &release.indexer) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => true,
            };
            same_indexer
                && close_size(b.size, release.size)
                && close_time(b.published_at, release.published_at)
        }))
    }

    /// Whether a torrent with this info hash is blocked for the title.
    pub async fn hash_blocked(&self, title_id: Option<i64>, hash: &str) -> Result<bool> {
        let mut query = row::Entity::find().filter(row::Column::TorrentInfoHash.eq(hash.to_uppercase()));
        if let Some(id) = title_id {
            query = query.filter(row::Column::TitleId.eq(id));
        }
        Ok(query.count(self.db.conn()).await? > 0)
    }

    /// One page of the blocklist, newest first.
    pub async fn page(
        &self,
        paging: Paging,
        media_type: Option<&str>,
        title_id: Option<i64>,
    ) -> Result<Page<BlocklistItem>> {
        let mut query = row::Entity::find();
        if let Some(media_type) = media_type {
            query = query.filter(row::Column::MediaType.eq(media_type));
        }
        if let Some(title_id) = title_id {
            query = query.filter(row::Column::TitleId.eq(title_id));
        }
        let paginator = query
            .order_by_desc(row::Column::BlockedAt)
            .order_by_desc(row::Column::Id)
            .paginate(self.db.conn(), paging.page_size());
        let total = paginator.num_items().await?;
        let rows = paginator.fetch_page(paging.page() - 1).await?;
        let title_ids: Vec<i64> = rows.iter().filter_map(|r| r.title_id).collect();
        let names = title_names(&self.db, &title_ids).await?;
        let records = rows
            .into_iter()
            .map(|r| {
                let name = r.title_id.and_then(|id| names.get(&id).cloned());
                view(r, name)
            })
            .collect();
        Ok(paging.page_of(total, records))
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        let gone = row::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        if gone.rows_affected == 0 {
            return Err(Error::not_found(format!("blocklist entry {id}")));
        }
        Ok(())
    }

    /// Removes the entries with these ids; gives back how many there were.
    pub async fn delete_many(&self, ids: &[i64]) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let ids = ids.to_vec();
        self.db
            .write(|txn| {
                let ids = ids.clone();
                async move {
                    let gone =
                        row::Entity::delete_many().filter(row::Column::Id.is_in(ids)).exec(&*txn).await?;
                    Ok::<_, Error>(gone.rows_affected)
                }
            })
            .await
    }

    /// Empties the blocklist; gives back how many entries there were.
    pub async fn clear(&self) -> Result<u64> {
        self.db
            .write(|txn| async move {
                let gone = row::Entity::delete_many().filter(Condition::all()).exec(&*txn).await?;
                Ok::<_, Error>(gone.rows_affected)
            })
            .await
    }

    /// Removes the entries of titles that are no longer in the library.
    pub async fn forget_titles(&self, title_ids: &[i64]) -> Result<u64> {
        if title_ids.is_empty() {
            return Ok(0);
        }
        let ids = title_ids.to_vec();
        self.db
            .write(|txn| {
                let ids = ids.clone();
                async move {
                    let gone = row::Entity::delete_many()
                        .filter(row::Column::TitleId.is_in(ids))
                        .exec(&*txn)
                        .await?;
                    Ok::<_, Error>(gone.rows_affected)
                }
            })
            .await
    }
}

/// The names of the titles with these ids that are still in the library.
pub async fn title_names(db: &Db, ids: &[i64]) -> Result<std::collections::HashMap<i64, String>> {
    let mut out = std::collections::HashMap::new();
    let mut wanted = ids.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    for chunk in wanted.chunks(500) {
        let rows = mediarr_core::entity::title::Entity::find()
            .filter(mediarr_core::entity::title::Column::Id.is_in(chunk.iter().copied()))
            .all(db.conn())
            .await?;
        for title in rows {
            out.insert(title.id, title.name);
        }
    }
    Ok(out)
}
