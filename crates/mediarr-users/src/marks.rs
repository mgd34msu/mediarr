//! Statuses set by hand on titles of the request platform (upstream's `POST /media/:id/:status`
//! and `DELETE /media/:id`): marking a title available, processing, pending or deleted, and
//! clearing what is known of it.

use std::collections::BTreeMap;

use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder};

use crate::entity::{media_status, request, request_item};
use crate::error::{Error, Result};
use crate::media::{default_source, kept_id};
use crate::model::{MediaAvailability, MediaRequestStatus, MediaStatusInput, MediaStatusMark, MediaTitleRef};
use crate::placement::{Named, library_titles};
use crate::service::{Identity, Users};

/// Whether a request is over: its title was marked deleted after the request last moved.
/// One that still waits for a decision is not.
pub(crate) fn over(row: &request::Model, set: &[media_status::Model]) -> bool {
    row.status != MediaRequestStatus::Pending.as_str()
        && set.iter().any(|mark| {
            mark.status == MediaAvailability::Deleted.as_str()
                && mark.is_4k == row.is_4k
                && row.updated_at <= mark.created_at
        })
}

/// When a title was last marked deleted in one form, if it was.
pub(crate) fn deleted_at(set: &[media_status::Model], four_k: bool) -> Option<chrono::DateTime<chrono::Utc>> {
    set.iter()
        .filter(|mark| mark.is_4k == four_k && mark.status == MediaAvailability::Deleted.as_str())
        .map(|mark| mark.created_at)
        .max()
}

/// The status set by hand that stands for one form of a title, the latest of those given.
/// "Deleted" gives way to what came after it: a request that counts, or a file added since.
pub(crate) fn standing(
    set: &[media_status::Model],
    four_k: bool,
    requests: &[request::Model],
    newest_file: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<MediaAvailability> {
    let mark = set.iter().filter(|mark| mark.is_4k == four_k).max_by_key(|mark| mark.created_at)?;
    let status = MediaAvailability::parse(&mark.status)?;
    let outdated = status == MediaAvailability::Deleted
        && (newest_file.is_some_and(|added| added > mark.created_at)
            || requests.iter().any(|row| {
                row.is_4k == four_k
                    && !over(row, set)
                    && !matches!(
                        MediaRequestStatus::parse(&row.status),
                        MediaRequestStatus::Declined
                            | MediaRequestStatus::Failed
                            | MediaRequestStatus::Deleted
                    )
            }));
    (!outdated).then_some(status)
}

impl Users {
    /// The statuses set by hand for a title under any of its ids.
    pub(crate) async fn hand_set(
        &self,
        media_type: &str,
        ids: &BTreeMap<String, String>,
    ) -> Result<Vec<media_status::Model>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut any = Condition::any();
        for (scheme, id) in ids {
            any = any.add(
                Condition::all()
                    .add(media_status::Column::Source.eq(scheme.clone()))
                    .add(media_status::Column::ForeignId.eq(id.clone())),
            );
        }
        Ok(media_status::Entity::find()
            .filter(media_status::Column::MediaType.eq(media_type))
            .filter(any)
            .all(self.conn())
            .await?)
    }

    /// The titles whose status was set by hand, newest first; `status` keeps one status.
    pub async fn status_marks(&self, status: Option<MediaAvailability>) -> Result<Vec<MediaStatusMark>> {
        let mut query = media_status::Entity::find().order_by_desc(media_status::Column::CreatedAt);
        if let Some(status) = status {
            query = query.filter(media_status::Column::Status.eq(status.as_str()));
        }
        let rows = query.all(self.conn()).await?;
        let people = self.briefs(rows.iter().filter_map(|r| r.user_id).collect()).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                Some(MediaStatusMark {
                    id: row.id,
                    status: MediaAvailability::parse(&row.status)?,
                    user: row.user_id.and_then(|id| people.get(&id).cloned()),
                    media_type: row.media_type,
                    source: row.source,
                    foreign_id: row.foreign_id,
                    is_4k: row.is_4k,
                    title: row.title,
                    created_at: row.created_at,
                })
            })
            .collect())
    }

    /// Sets the status of a title by hand; `unknown` clears it, so that the requests, the
    /// library and the media servers say again.
    pub async fn set_status_mark(
        &self,
        input: MediaStatusInput,
        who: &Identity,
    ) -> Result<Option<MediaStatusMark>> {
        self.core().events().allow_change()?;
        let kind = self.kind_of(&input.media_type)?;
        let source = input
            .source
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_source(kind).to_string());
        let (source, foreign_id) = kept_id(&source, &input.foreign_id)?;
        if input.status == MediaAvailability::Blocklisted {
            return Err(Error::invalid("titles are blocklisted on the blocklist"));
        }
        let existing = media_status::Entity::find()
            .filter(media_status::Column::MediaType.eq(input.media_type.clone()))
            .filter(media_status::Column::Source.eq(source.clone()))
            .filter(media_status::Column::ForeignId.eq(foreign_id.clone()))
            .filter(media_status::Column::Is4k.eq(input.is_4k))
            .one(self.conn())
            .await?;
        if input.status == MediaAvailability::Unknown {
            if let Some(row) = existing {
                media_status::Entity::delete_by_id(row.id).exec(self.conn()).await?;
                self.core().events().deleted("mediaStatusMark", row.id);
                self.marked(&input.media_type, &source, &foreign_id).await;
            }
            return Ok(None);
        }
        if kind != mediarr_metadata::Kind::Series
            && kind != mediarr_metadata::Kind::Music
            && input.status == MediaAvailability::PartiallyAvailable
        {
            return Err(Error::invalid("only series and artists can be partly available"));
        }
        let title = match &existing {
            Some(row) => row.title.clone(),
            None => self.title_name(&input.media_type, &source, &foreign_id).await,
        };
        let saved = match existing {
            Some(row) => {
                let mut active: media_status::ActiveModel = row.into();
                active.status = Set(input.status.as_str().to_string());
                active.user_id = Set(Some(who.id()));
                active.created_at = Set(mediarr_db::now());
                active.update(self.conn()).await?
            }
            None => {
                media_status::ActiveModel {
                    media_type: Set(input.media_type.clone()),
                    source: Set(source),
                    foreign_id: Set(foreign_id),
                    is_4k: Set(input.is_4k),
                    status: Set(input.status.as_str().to_string()),
                    title: Set(title),
                    user_id: Set(Some(who.id())),
                    created_at: Set(mediarr_db::now()),
                    ..Default::default()
                }
                .insert(self.conn())
                .await?
            }
        };
        let view = self
            .status_marks(None)
            .await?
            .into_iter()
            .find(|m| m.id == saved.id)
            .ok_or_else(|| Error::not_found("the status set"))?;
        self.core().events().publish("mediaStatusMark", mediarr_core::Action::Updated, Some(view.id), &view);
        self.marked(&view.media_type, &view.source, &view.foreign_id).await;
        Ok(Some(view))
    }

    /// The name of a title: from a request or the metadata gateway, else its id.
    async fn title_name(&self, media_type: &str, source: &str, foreign_id: &str) -> String {
        if let Ok(Some(row)) = request::Entity::find()
            .filter(request::Column::MediaType.eq(media_type))
            .filter(request::Column::Source.eq(source))
            .filter(request::Column::ForeignId.eq(foreign_id))
            .one(self.conn())
            .await
        {
            return row.title;
        }
        match self.summary(media_type, source, foreign_id).await {
            Ok((summary, _)) => summary.title.chars().take(500).collect(),
            Err(_) => foreign_id.to_string(),
        }
    }

    /// Clears what the request platform knows of a title: its requests and the statuses set by
    /// hand (upstream removes the media with its requests). The library and the blocklist are
    /// left as they are.
    pub async fn clear_media(&self, target: &MediaTitleRef) -> Result<u64> {
        self.core().events().allow_change()?;
        let kind = self.kind_of(&target.media_type)?;
        let source = target
            .source
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_source(kind).to_string());
        let media_type = target.media_type.clone();
        let foreign_id = target.foreign_id.trim().to_string();
        let (requests, marks) = self
            .core()
            .db()
            .write(|txn| {
                let (media_type, source, foreign_id) =
                    (media_type.clone(), source.clone(), foreign_id.clone());
                async move {
                    let rows = request::Entity::find()
                        .filter(request::Column::MediaType.eq(media_type.clone()))
                        .filter(request::Column::Source.eq(source.clone()))
                        .filter(request::Column::ForeignId.eq(foreign_id.clone()))
                        .all(&*txn)
                        .await?;
                    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
                    if !ids.is_empty() {
                        request_item::Entity::delete_many()
                            .filter(request_item::Column::RequestId.is_in(ids.clone()))
                            .exec(&*txn)
                            .await?;
                        request::Entity::delete_many()
                            .filter(request::Column::Id.is_in(ids.clone()))
                            .exec(&*txn)
                            .await?;
                    }
                    let marks = media_status::Entity::find()
                        .filter(media_status::Column::MediaType.eq(media_type))
                        .filter(media_status::Column::Source.eq(source))
                        .filter(media_status::Column::ForeignId.eq(foreign_id))
                        .all(&*txn)
                        .await?;
                    let mark_ids: Vec<i64> = marks.iter().map(|m| m.id).collect();
                    if !mark_ids.is_empty() {
                        media_status::Entity::delete_many()
                            .filter(media_status::Column::Id.is_in(mark_ids.clone()))
                            .exec(&*txn)
                            .await?;
                    }
                    Ok::<_, Error>((ids, mark_ids))
                }
            })
            .await?;
        for id in &requests {
            self.core().events().deleted("mediaRequest", *id);
        }
        for id in &marks {
            self.core().events().deleted("mediaStatusMark", *id);
        }
        Ok((requests.len() + marks.len()) as u64)
    }

    /// The library title of a title of the request platform, for deleting its files. An id
    /// that names several titles is refused: the files of the wrong one would go.
    pub async fn library_title_of(&self, target: &MediaTitleRef) -> Result<Option<i64>> {
        let kind = self.kind_of(&target.media_type)?;
        let source = target
            .source
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_source(kind).to_string());
        let id = target.foreign_id.trim().to_string();
        let found = library_titles(self, &target.media_type, &source, std::slice::from_ref(&id)).await?;
        match found.get(&id).map(Named::all).unwrap_or_default().as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            _ => Err(Error::conflict(
                "several titles in the library have this id; delete the files of the right one in the library",
            )),
        }
    }

    /// The ratings of a title on IMDb, Rotten Tomatoes and Metacritic (upstream's
    /// `ratingscombined`), from OMDb through the metadata gateway. Fails when the gateway has
    /// no OMDb key or the title has no IMDb id.
    pub async fn title_ratings(
        &self,
        media_type: &str,
        source: Option<&str>,
        foreign_id: &str,
    ) -> Result<mediarr_metadata::providers::omdb::ExternalRatings> {
        let kind = self.kind_of(media_type)?;
        if kind == mediarr_metadata::Kind::Music {
            return Err(Error::invalid("music has no ratings of this kind"));
        }
        let gateway = self.gateway()?;
        if !gateway.has_omdb_key() {
            return Err(Error::Unavailable(
                "ratings need an OMDb key, and none is set: give one in the metadata settings".into(),
            ));
        }
        let source = source.filter(|s| !s.is_empty()).unwrap_or(default_source(kind));
        let imdb = if source == "imdb" {
            foreign_id.to_string()
        } else {
            let (summary, _) = self.summary(media_type, source, foreign_id).await?;
            summary.ids.get("imdb").cloned().ok_or_else(|| Error::not_found("an IMDb id of this title"))?
        };
        Ok(gateway.external_ratings(&imdb).await?)
    }
}
