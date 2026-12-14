//! Blocklisting the films of a whole collection, and the task that blocklists the films and
//! series of the blocklisted keywords.

use std::collections::HashSet;
use std::time::Duration;

use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use mediarr_metadata::Kind;
use mediarr_metadata::discover::{DiscoverHit, DiscoverList, DiscoverMedia, DiscoverQuery};

use crate::entity::blocklist;
use crate::error::{Error, Result};
use crate::model::{MediaRequestBlockBatch, MediaRequestKeywordBlocks};
use crate::service::{Identity, Users};

/// The pause between two lists asked of the metadata gateway by the keywords task.
const GATEWAY_PAUSE: Duration = Duration::from_millis(250);

/// A title to put on the blocklist.
#[derive(Debug, Clone)]
struct Planned {
    media_type: String,
    source: String,
    foreign_id: String,
    title: String,
}

impl Planned {
    fn of(media_type: &str, hit: &DiscoverHit) -> Option<Self> {
        let id = hit.ids.get(&hit.source)?.trim();
        if id.is_empty() {
            return None;
        }
        Some(Self {
            media_type: media_type.to_string(),
            source: hit.source.clone(),
            foreign_id: id.to_string(),
            title: hit.title.trim().chars().take(500).collect(),
        })
    }
}

impl Users {
    /// Puts every film of a collection on the blocklist; those already on it stay as they are.
    pub async fn block_collection(
        &self,
        collection_id: &str,
        who: &Identity,
    ) -> Result<MediaRequestBlockBatch> {
        self.core().events().allow_change()?;
        let media_type = self.media_type_of(Kind::Movie).ok_or_else(|| {
            Error::invalid("films cannot be requested here, so there is no blocklist of them")
        })?;
        let (detail, _) = self.gateway()?.collection(collection_id.trim()).await?;
        let planned: Vec<Planned> =
            detail.parts.iter().filter_map(|hit| Planned::of(&media_type, hit)).collect();
        let reason = format!("Part of the collection {}", detail.name.trim());
        let added = self.add_blocks(planned.clone(), Some(who.id()), Some(reason), None).await?;
        Ok(MediaRequestBlockBatch { added, total: planned.len() as u64 })
    }

    /// Takes every film of a collection off the blocklist.
    pub async fn unblock_collection(&self, collection_id: &str) -> Result<MediaRequestBlockBatch> {
        self.core().events().allow_change()?;
        let media_type = self.media_type_of(Kind::Movie).ok_or_else(|| {
            Error::invalid("films cannot be requested here, so there is no blocklist of them")
        })?;
        let (detail, _) = self.gateway()?.collection(collection_id.trim()).await?;
        let planned: Vec<Planned> =
            detail.parts.iter().filter_map(|hit| Planned::of(&media_type, hit)).collect();
        let total = planned.len() as u64;
        let removed: Vec<i64> = self
            .core()
            .db()
            .write(|txn| {
                let planned = planned.clone();
                async move {
                    let mut removed = Vec::new();
                    for part in planned {
                        let rows = blocklist::Entity::find()
                            .filter(blocklist::Column::MediaType.eq(part.media_type.clone()))
                            .filter(blocklist::Column::Source.eq(part.source.clone()))
                            .filter(blocklist::Column::ForeignId.eq(part.foreign_id.clone()))
                            .all(&*txn)
                            .await?;
                        for row in rows {
                            blocklist::Entity::delete_by_id(row.id).exec(&*txn).await?;
                            removed.push(row.id);
                        }
                    }
                    Ok::<_, Error>(removed)
                }
            })
            .await?;
        for id in &removed {
            self.core().events().deleted("mediaRequestBlock", *id);
        }
        Ok(MediaRequestBlockBatch { added: removed.len() as u64, total })
    }

    /// Puts the titles not on the blocklist yet on it, in one write. Gives how many were added.
    async fn add_blocks(
        &self,
        planned: Vec<Planned>,
        user_id: Option<i64>,
        reason: Option<String>,
        keyword: Option<i64>,
    ) -> Result<u64> {
        let mut seen = HashSet::new();
        let planned: Vec<Planned> = planned
            .into_iter()
            .filter(|p| seen.insert((p.media_type.clone(), p.source.clone(), p.foreign_id.clone())))
            .collect();
        if planned.is_empty() {
            return Ok(0);
        }
        let added: Vec<i64> = self
            .core()
            .db()
            .write(|txn| {
                let planned = planned.clone();
                let reason = reason.clone();
                async move {
                    let mut added = Vec::new();
                    for part in planned {
                        let exists = blocklist::Entity::find()
                            .filter(blocklist::Column::MediaType.eq(part.media_type.clone()))
                            .filter(blocklist::Column::Source.eq(part.source.clone()))
                            .filter(blocklist::Column::ForeignId.eq(part.foreign_id.clone()))
                            .one(&*txn)
                            .await?
                            .is_some();
                        if exists {
                            continue;
                        }
                        let row = blocklist::ActiveModel {
                            media_type: Set(part.media_type),
                            source: Set(part.source),
                            foreign_id: Set(part.foreign_id),
                            title: Set(part.title),
                            user_id: Set(user_id),
                            reason: Set(reason.clone()),
                            created_at: Set(mediarr_db::now()),
                            keyword_id: Set(keyword),
                            ..Default::default()
                        }
                        .insert(&*txn)
                        .await?;
                        added.push(row.id);
                    }
                    Ok::<_, Error>(added)
                }
            })
            .await?;
        if !added.is_empty() {
            let views = self.blocklist().await?;
            for view in views.iter().filter(|v| added.contains(&v.id)) {
                self.core().events().publish(
                    "mediaRequestBlock",
                    mediarr_core::Action::Created,
                    Some(view.id),
                    view,
                );
            }
        }
        Ok(added.len() as u64)
    }

    /// Upstream's "Process Blocklisted Tags" job: takes off the blocklist what keywords no
    /// longer named put there, then puts on it the films and series of each named keyword,
    /// as many pages of each as the settings say, in the blocklist region and language.
    pub async fn block_keywords(&self) -> Result<MediaRequestKeywordBlocks> {
        self.core().events().allow_change()?;
        let settings = self.request_settings();
        let keywords = settings.blocklisted_keywords.clone();
        let mut stale = blocklist::Entity::delete_many().filter(blocklist::Column::KeywordId.is_not_null());
        if !keywords.is_empty() {
            stale = stale.filter(blocklist::Column::KeywordId.is_not_in(keywords.clone()));
        }
        let removed = stale.exec(self.conn()).await?.rows_affected;
        let gateway = self.gateway()?;
        let region = Some(settings.blocklist_region.trim().to_string()).filter(|r| !r.is_empty());
        let language = settings.blocklist_language.trim().to_lowercase();
        let mut added = 0u64;
        let mut failures = Vec::new();
        for keyword in keywords {
            for (media, kind) in [(DiscoverMedia::Movie, Kind::Movie), (DiscoverMedia::Series, Kind::Series)]
            {
                let Some(media_type) = self.media_type_of(kind) else { continue };
                let mut page = 1u32;
                while page <= settings.blocklisted_keyword_pages {
                    let mut query =
                        DiscoverQuery::new(Some(media), DiscoverList::Keyword { id: keyword }, page);
                    query.region = region.clone();
                    let found = match gateway.discover(&query).await {
                        Ok((found, _)) => found,
                        Err(error) => {
                            failures.push(format!("keyword {keyword}: {error}"));
                            break;
                        }
                    };
                    let planned: Vec<Planned> = found
                        .results
                        .iter()
                        .filter(|hit| {
                            language.is_empty()
                                || hit
                                    .original_language
                                    .as_deref()
                                    .is_some_and(|l| l.eq_ignore_ascii_case(&language))
                        })
                        .filter_map(|hit| Planned::of(&media_type, hit))
                        .collect();
                    let reason = format!("Carries the blocklisted keyword {keyword}");
                    added += self.add_blocks(planned, None, Some(reason), Some(keyword)).await?;
                    if page >= found.total_pages {
                        break;
                    }
                    page += 1;
                    tokio::time::sleep(GATEWAY_PAUSE).await;
                }
            }
        }
        Ok(MediaRequestKeywordBlocks { added, removed, failures })
    }
}
