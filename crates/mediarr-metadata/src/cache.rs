//! The persistent cache of what providers answered.
//!
//! One row is the answer to one GET: the body, or the fact that the provider said the thing
//! does not exist. Rows are found by provider and address; the address never contains a key
//! or token (see [`crate::fetch::Ask`]).
//!
//! # How long an answer is good for
//!
//! | class | what | found | not found |
//! |---|---|---|---|
//! | `search` | results of a search | 2 hours | 2 hours |
//! | `details` | one title | 12 hours | 6 hours |
//! | `children` | seasons, episodes, albums, releases | 12 hours | 6 hours |
//! | `artwork` | lists of pictures | 24 hours | 24 hours |
//! | `crossReference` | lookups by another provider's identifier | 7 days | 1 day |
//! | `sceneMapping` | scene numbering and names | 3 hours | 3 hours |
//! | `animeList` | the anime list | 24 hours | 1 hour |
//!
//! Details follow the twelve hours after which Sonarr refreshes a series, scene mappings the
//! three hours of its scene mapping task, the anime list the daily update Bazarr makes.
//!
//! An answer past its time is not thrown away. It is asked for again with the validators the
//! provider gave (`ETag`, `Last-Modified`), and when the provider cannot be asked it is
//! served as it is, marked stale. Answers somebody asked for in the last thirty days are
//! asked for again in the background, which does not count as use; the rest goes out of date.
//! Housekeeping removes answers that have been out of date for longer than the user allows,
//! and the least recently used ones when the cache is larger than the user allows.

use mediarr_db::sea_orm;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::sea_query::{Expr, Func, OnConflict};
use mediarr_db::sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, FromQueryResult, QueryFilter, QueryOrder, QuerySelect,
};

use crate::entity::cache;
use crate::error::Result;

/// What kind of answer a request gives; decides how long the answer is kept.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Class {
    Search,
    Details,
    Children,
    Artwork,
    CrossReference,
    SceneMapping,
    AnimeList,
}

const HOUR: u64 = 3600;
/// An answer nobody asked for in this time is not kept current any more.
const IN_USE: chrono::TimeDelta = chrono::TimeDelta::days(30);

impl Class {
    pub const ALL: [Class; 7] = [
        Class::Search,
        Class::Details,
        Class::Children,
        Class::Artwork,
        Class::CrossReference,
        Class::SceneMapping,
        Class::AnimeList,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Class::Search => "search",
            Class::Details => "details",
            Class::Children => "children",
            Class::Artwork => "artwork",
            Class::CrossReference => "crossReference",
            Class::SceneMapping => "sceneMapping",
            Class::AnimeList => "animeList",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.name() == name)
    }

    /// How long an answer of this class is served without asking again.
    pub fn lifetime(self) -> Duration {
        Duration::from_secs(match self {
            Class::Search => 2 * HOUR,
            Class::Details | Class::Children => 12 * HOUR,
            Class::Artwork | Class::AnimeList => 24 * HOUR,
            Class::CrossReference => 7 * 24 * HOUR,
            Class::SceneMapping => 3 * HOUR,
        })
    }

    /// How long "not found" is believed.
    pub fn lifetime_of_absence(self) -> Duration {
        Duration::from_secs(match self {
            Class::Search => 2 * HOUR,
            Class::Details | Class::Children => 6 * HOUR,
            Class::Artwork | Class::CrossReference => 24 * HOUR,
            Class::SceneMapping => 3 * HOUR,
            Class::AnimeList => HOUR,
        })
    }
}

/// An answer to keep.
#[derive(Debug, Clone)]
pub struct Entry<'a> {
    pub provider: &'a str,
    pub class: Class,
    pub key: &'a str,
    pub found: bool,
    pub body: &'a str,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub lifetime: Duration,
    /// Somebody asked for the answer; false when it is only kept current in the background.
    pub used: bool,
}

/// What the cache holds for one provider and class.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassStatistics {
    pub provider: String,
    pub class: String,
    /// Answers kept, including the ones that say "not found".
    pub entries: i64,
    /// Of those, the ones that say "not found".
    pub not_found: i64,
    /// Of those, the ones past their time.
    pub expired: i64,
    pub bytes: i64,
}

/// Which answers to remove.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub provider: Option<String>,
    pub class: Option<Class>,
    /// Only answers past their time.
    pub expired_only: bool,
}

#[derive(Debug, FromQueryResult)]
struct Counted {
    provider: String,
    class: String,
    found: bool,
    entries: i64,
    bytes: Option<i64>,
}

#[derive(Debug, FromQueryResult)]
struct Sized {
    id: i64,
    size: i64,
}

fn later(from: DateTime<Utc>, by: Duration) -> DateTime<Utc> {
    from + chrono::Duration::from_std(by).unwrap_or(chrono::Duration::MAX)
}

fn earlier(from: DateTime<Utc>, by: Duration) -> DateTime<Utc> {
    from - chrono::Duration::from_std(by).unwrap_or(chrono::Duration::MAX)
}

#[derive(Debug, Clone)]
pub struct Store {
    db: Db,
}

impl Store {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn get(&self, provider: &str, key: &str) -> Result<Option<cache::Model>> {
        Ok(cache::Entity::find()
            .filter(cache::Column::Provider.eq(provider))
            .filter(cache::Column::Key.eq(key))
            .one(self.db.conn())
            .await?)
    }

    /// Keeps an answer in place of whatever was kept for the same request.
    pub async fn put(&self, entry: Entry<'_>) -> Result<DateTime<Utc>> {
        let now = mediarr_db::now();
        let row = cache::ActiveModel {
            provider: Set(entry.provider.to_string()),
            class: Set(entry.class.name().to_string()),
            key: Set(entry.key.to_string()),
            found: Set(entry.found),
            body: Set(entry.body.to_string()),
            etag: Set(entry.etag),
            last_modified: Set(entry.last_modified),
            fetched_at: Set(now),
            validated_at: Set(now),
            expires_at: Set(later(now, entry.lifetime)),
            last_used_at: Set(now),
            size: Set(entry.body.len() as i64),
            ..Default::default()
        };
        let mut replaced = vec![
            cache::Column::Class,
            cache::Column::Found,
            cache::Column::Body,
            cache::Column::Etag,
            cache::Column::LastModified,
            cache::Column::FetchedAt,
            cache::Column::ValidatedAt,
            cache::Column::ExpiresAt,
            cache::Column::Size,
        ];
        if entry.used {
            replaced.push(cache::Column::LastUsedAt);
        }
        cache::Entity::insert(row)
            .on_conflict(
                OnConflict::columns([cache::Column::Provider, cache::Column::Key])
                    .update_columns(replaced)
                    .to_owned(),
            )
            .exec(self.db.conn())
            .await?;
        Ok(now)
    }

    /// The provider said the answer it gave before still holds: it is good for another
    /// lifetime, and the body stays as it is. `used` as in [`Entry`].
    pub async fn confirm(&self, id: i64, lifetime: Duration, used: bool) -> Result<()> {
        let now = mediarr_db::now();
        let mut update = cache::Entity::update_many()
            .col_expr(cache::Column::ValidatedAt, Expr::value(now))
            .col_expr(cache::Column::ExpiresAt, Expr::value(later(now, lifetime)));
        if used {
            update = update.col_expr(cache::Column::LastUsedAt, Expr::value(now));
        }
        update.filter(cache::Column::Id.eq(id)).exec(self.db.conn()).await?;
        Ok(())
    }

    /// Notes that an answer was served. Written at most once an hour for one answer.
    pub async fn used(&self, row: &cache::Model) -> Result<()> {
        let now = mediarr_db::now();
        if now - row.last_used_at < chrono::Duration::hours(1) {
            return Ok(());
        }
        cache::Entity::update_many()
            .col_expr(cache::Column::LastUsedAt, Expr::value(now))
            .filter(cache::Column::Id.eq(row.id))
            .exec(self.db.conn())
            .await?;
        Ok(())
    }

    pub async fn statistics(&self) -> Result<Vec<ClassStatistics>> {
        let counted = |expired: bool| {
            let mut query = cache::Entity::find()
                .select_only()
                .column(cache::Column::Provider)
                .column(cache::Column::Class)
                .column(cache::Column::Found)
                .column_as(cache::Column::Id.count(), "entries")
                .column_as(
                    Expr::from(Func::cast_as(Func::sum(Expr::col(cache::Column::Size)), "bigint")),
                    "bytes",
                )
                .group_by(cache::Column::Provider)
                .group_by(cache::Column::Class)
                .group_by(cache::Column::Found);
            if expired {
                query = query.filter(cache::Column::ExpiresAt.lte(mediarr_db::now()));
            }
            query.into_model::<Counted>().all(self.db.conn())
        };
        let mut out: Vec<ClassStatistics> = Vec::new();
        let slot = |out: &mut Vec<ClassStatistics>, provider: &str, class: &str| -> usize {
            match out.iter().position(|s| s.provider == provider && s.class == class) {
                Some(index) => index,
                None => {
                    out.push(ClassStatistics {
                        provider: provider.to_string(),
                        class: class.to_string(),
                        entries: 0,
                        not_found: 0,
                        expired: 0,
                        bytes: 0,
                    });
                    out.len() - 1
                }
            }
        };
        for row in counted(false).await? {
            let index = slot(&mut out, &row.provider, &row.class);
            out[index].entries += row.entries;
            out[index].bytes += row.bytes.unwrap_or(0);
            if !row.found {
                out[index].not_found += row.entries;
            }
        }
        for row in counted(true).await? {
            let index = slot(&mut out, &row.provider, &row.class);
            out[index].expired += row.entries;
        }
        out.sort_by(|a, b| (&a.provider, &a.class).cmp(&(&b.provider, &b.class)));
        Ok(out)
    }

    /// Removes the selected answers and says how many there were.
    pub async fn purge(&self, selection: &Selection) -> Result<u64> {
        let mut delete = cache::Entity::delete_many();
        if let Some(provider) = &selection.provider {
            delete = delete.filter(cache::Column::Provider.eq(provider.as_str()));
        }
        if let Some(class) = selection.class {
            delete = delete.filter(cache::Column::Class.eq(class.name()));
        }
        if selection.expired_only {
            delete = delete.filter(cache::Column::ExpiresAt.lte(mediarr_db::now()));
        }
        Ok(delete.exec(self.db.conn()).await?.rows_affected)
    }

    /// Removes answers that have been out of date for longer than `keep_stale`, then the
    /// least recently used ones until at most `max_bytes` are kept. Says how many answers and
    /// bytes went.
    pub async fn prune(&self, keep_stale: Duration, max_bytes: u64) -> Result<(u64, u64)> {
        let before = self.total_bytes().await?;
        let cutoff = earlier(mediarr_db::now(), keep_stale);
        let mut removed = cache::Entity::delete_many()
            .filter(cache::Column::ExpiresAt.lte(cutoff))
            .exec(self.db.conn())
            .await?
            .rows_affected;
        let mut total = self.total_bytes().await?;
        while total > max_bytes {
            let oldest = cache::Entity::find()
                .select_only()
                .column(cache::Column::Id)
                .column(cache::Column::Size)
                .order_by_asc(cache::Column::LastUsedAt)
                .order_by_asc(cache::Column::Id)
                .limit(200)
                .into_model::<Sized>()
                .all(self.db.conn())
                .await?;
            if oldest.is_empty() {
                break;
            }
            let mut going = Vec::new();
            for row in oldest {
                if total <= max_bytes {
                    break;
                }
                total = total.saturating_sub(row.size.max(0) as u64);
                going.push(row.id);
            }
            removed += cache::Entity::delete_many()
                .filter(cache::Column::Id.is_in(going))
                .exec(self.db.conn())
                .await?
                .rows_affected;
        }
        Ok((removed, before.saturating_sub(self.total_bytes().await?)))
    }

    pub async fn total_bytes(&self) -> Result<u64> {
        let total: Option<Option<i64>> = cache::Entity::find()
            .select_only()
            .column_as(
                Expr::from(Func::cast_as(Func::sum(Expr::col(cache::Column::Size)), "bigint")),
                "bytes",
            )
            .into_tuple()
            .one(self.db.conn())
            .await?;
        Ok(total.flatten().unwrap_or(0).max(0) as u64)
    }

    /// Answers to ask for again, oldest first: the ones past their time that somebody still
    /// uses, or all of them. Searches are left out; nobody waits for an old search to be
    /// current again.
    pub async fn due(
        &self,
        provider: Option<&str>,
        all: bool,
        after: i64,
        limit: u64,
    ) -> Result<Vec<cache::Model>> {
        let mut query = cache::Entity::find()
            .filter(cache::Column::Class.ne(Class::Search.name()))
            .filter(cache::Column::Id.gt(after));
        if let Some(provider) = provider {
            query = query.filter(cache::Column::Provider.eq(provider));
        }
        if !all {
            let now = mediarr_db::now();
            query = query
                .filter(cache::Column::ExpiresAt.lte(now))
                .filter(cache::Column::LastUsedAt.gt(now - IN_USE));
        }
        Ok(query.order_by_asc(cache::Column::Id).limit(limit).all(self.db.conn()).await?)
    }
}
