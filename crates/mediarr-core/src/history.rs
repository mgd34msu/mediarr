//! What happened to the titles of the library: releases grabbed, files imported, downloads
//! that failed, files deleted and renamed (upstream's `MovieHistory`, `EpisodeHistory` and
//! `EntityHistory`, for every media type).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Query;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::entity::{history, title};
use crate::error::{Error, Result};
use crate::events::{Action, EventBus};
use crate::paging::{Page, Paging};

/// Event resource of history records.
pub const HISTORY_RESOURCE: &str = "history";

/// What a history record tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum HistoryEventType {
    Unknown,
    /// A release was sent to a download client.
    Grabbed,
    /// A finished download was imported.
    DownloadFolderImported,
    /// A download failed, or was marked as failed.
    DownloadFailed,
    /// A file was deleted.
    FileDeleted,
    /// A file that was already in the title's folder was added to the library.
    FolderImported,
    /// A file was renamed.
    FileRenamed,
    /// A download was removed from the queue without importing it.
    DownloadIgnored,
    /// The tags of a file were written (music).
    FileRetagged,
    /// Only some of a finished download could be imported.
    ImportIncomplete,
}

impl HistoryEventType {
    pub const ALL: [HistoryEventType; 10] = [
        HistoryEventType::Unknown,
        HistoryEventType::Grabbed,
        HistoryEventType::DownloadFolderImported,
        HistoryEventType::DownloadFailed,
        HistoryEventType::FileDeleted,
        HistoryEventType::FolderImported,
        HistoryEventType::FileRenamed,
        HistoryEventType::DownloadIgnored,
        HistoryEventType::FileRetagged,
        HistoryEventType::ImportIncomplete,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            HistoryEventType::Unknown => "unknown",
            HistoryEventType::Grabbed => "grabbed",
            HistoryEventType::DownloadFolderImported => "downloadFolderImported",
            HistoryEventType::DownloadFailed => "downloadFailed",
            HistoryEventType::FileDeleted => "fileDeleted",
            HistoryEventType::FolderImported => "folderImported",
            HistoryEventType::FileRenamed => "fileRenamed",
            HistoryEventType::DownloadIgnored => "downloadIgnored",
            HistoryEventType::FileRetagged => "fileRetagged",
            HistoryEventType::ImportIncomplete => "importIncomplete",
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::ALL.into_iter().find(|t| t.as_str() == text).unwrap_or(HistoryEventType::Unknown)
    }
}

/// One record of the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MediaHistoryRecord)]
pub struct HistoryRecord {
    pub id: i64,
    pub media_type: String,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    #[schema(required = true)]
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub event_type: HistoryEventType,
    /// The release or file the record is about.
    pub source_title: String,
    /// The quality as the release pipeline describes it.
    #[schema(required = true)]
    pub quality: Option<serde_json::Value>,
    #[schema(required = true)]
    pub quality_name: Option<String>,
    pub languages: Vec<String>,
    /// Names of the custom formats it matched.
    pub custom_formats: Vec<String>,
    pub custom_format_score: i32,
    /// The download client's id for the download.
    #[schema(required = true)]
    pub download_id: Option<String>,
    /// Whatever else is known: the indexer, the client, paths, the reason for a failure.
    pub data: BTreeMap<String, String>,
    pub date: DateTime<Utc>,
}

/// A record to add.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewHistory {
    pub media_type: String,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub event_type: Option<HistoryEventType>,
    pub source_title: String,
    pub quality: Option<serde_json::Value>,
    pub quality_name: Option<String>,
    pub languages: Vec<String>,
    pub custom_formats: Vec<String>,
    pub custom_format_score: i32,
    pub download_id: Option<String>,
    pub data: BTreeMap<String, String>,
}

/// Which records to list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Page to return, counted from 1.
    #[serde(deserialize_with = "crate::paging::count")]
    pub page: u64,
    /// Records per page, at most 1000.
    #[serde(deserialize_with = "crate::paging::count")]
    pub page_size: u64,
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    #[param(value_type = i64, required = false)]
    pub title_id: Option<i64>,
    #[param(value_type = i64, required = false)]
    pub version_id: Option<i64>,
    /// Only records of this kind.
    #[param(value_type = HistoryEventType, required = false)]
    pub event_type: Option<HistoryEventType>,
    #[param(value_type = String, required = false)]
    pub download_id: Option<String>,
    /// Oldest first instead of newest first.
    pub ascending: bool,
}

impl Default for HistoryQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 50,
            media_type: None,
            title_id: None,
            version_id: None,
            event_type: None,
            download_id: None,
            ascending: false,
        }
    }
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn view(row: history::Model) -> HistoryRecord {
    HistoryRecord {
        id: row.id,
        media_type: row.media_type,
        title_id: row.title_id,
        version_id: row.version_id,
        item_ids: row
            .item_ids
            .as_array()
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default(),
        event_type: HistoryEventType::parse(&row.event_type),
        source_title: row.source_title,
        quality: row.quality,
        quality_name: row.quality_name,
        languages: strings(&row.languages),
        custom_formats: strings(&row.custom_formats),
        custom_format_score: row.custom_format_score,
        download_id: row.download_id,
        data: serde_json::from_value(row.data).unwrap_or_default(),
        date: row.date,
    }
}

/// The history of the library.
#[derive(Debug, Clone)]
pub struct History {
    db: Db,
    events: EventBus,
}

impl History {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    /// Adds a record.
    pub async fn record(&self, new: NewHistory) -> Result<HistoryRecord> {
        let row = history::ActiveModel {
            media_type: Set(new.media_type),
            title_id: Set(new.title_id),
            version_id: Set(new.version_id),
            item_ids: Set(serde_json::json!(new.item_ids)),
            event_type: Set(new.event_type.unwrap_or(HistoryEventType::Unknown).as_str().to_string()),
            source_title: Set(crate::text::fitted(&new.source_title, 2000)),
            quality: Set(new.quality),
            quality_name: Set(new.quality_name),
            languages: Set(serde_json::json!(new.languages)),
            custom_formats: Set(serde_json::json!(new.custom_formats)),
            custom_format_score: Set(new.custom_format_score),
            download_id: Set(new.download_id),
            data: Set(serde_json::to_value(&new.data).unwrap_or_else(|_| serde_json::json!({}))),
            date: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await?;
        let record = view(row);
        self.events.publish(HISTORY_RESOURCE, Action::Created, Some(record.id), &record);
        Ok(record)
    }

    pub async fn get(&self, id: i64) -> Result<HistoryRecord> {
        history::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(view)
            .ok_or_else(|| Error::not_found(format!("history record {id}")))
    }

    /// One page of records, newest first unless asked otherwise.
    pub async fn list(&self, query: &HistoryQuery) -> Result<Page<HistoryRecord>> {
        let paging = Paging::new(query.page, query.page_size)?;
        let mut find = history::Entity::find();
        if let Some(media_type) = &query.media_type {
            find = find.filter(history::Column::MediaType.eq(media_type.clone()));
        }
        if let Some(title_id) = query.title_id {
            find = find.filter(history::Column::TitleId.eq(title_id));
        }
        if let Some(version_id) = query.version_id {
            find = find.filter(history::Column::VersionId.eq(version_id));
        }
        if let Some(event_type) = query.event_type {
            find = find.filter(history::Column::EventType.eq(event_type.as_str()));
        }
        if let Some(download_id) = &query.download_id {
            find = find.filter(history::Column::DownloadId.eq(download_id.clone()));
        }
        let total = find.clone().count(self.db.conn()).await?;
        find = if query.ascending {
            find.order_by_asc(history::Column::Date).order_by_asc(history::Column::Id)
        } else {
            find.order_by_desc(history::Column::Date).order_by_desc(history::Column::Id)
        };
        let rows = find.offset(paging.offset()).limit(paging.page_size()).all(self.db.conn()).await?;
        Ok(paging.page_of(total, rows.into_iter().map(view).collect()))
    }

    /// Every record since a moment, oldest first.
    pub async fn since(
        &self,
        since: DateTime<Utc>,
        event_type: Option<HistoryEventType>,
    ) -> Result<Vec<HistoryRecord>> {
        let mut find = history::Entity::find().filter(history::Column::Date.gte(since));
        if let Some(event_type) = event_type {
            find = find.filter(history::Column::EventType.eq(event_type.as_str()));
        }
        let rows = find.order_by_asc(history::Column::Date).all(self.db.conn()).await?;
        Ok(rows.into_iter().map(view).collect())
    }

    /// The records of a title, newest first.
    pub async fn of_title(
        &self,
        title_id: i64,
        event_type: Option<HistoryEventType>,
    ) -> Result<Vec<HistoryRecord>> {
        let mut find = history::Entity::find().filter(history::Column::TitleId.eq(title_id));
        if let Some(event_type) = event_type {
            find = find.filter(history::Column::EventType.eq(event_type.as_str()));
        }
        let rows = find
            .order_by_desc(history::Column::Date)
            .order_by_desc(history::Column::Id)
            .all(self.db.conn())
            .await?;
        Ok(rows.into_iter().map(view).collect())
    }

    /// The records of one download, newest first.
    pub async fn of_download(&self, download_id: &str) -> Result<Vec<HistoryRecord>> {
        let rows = history::Entity::find()
            .filter(history::Column::DownloadId.eq(download_id))
            .order_by_desc(history::Column::Date)
            .all(self.db.conn())
            .await?;
        Ok(rows.into_iter().map(view).collect())
    }

    /// The newest record of a kind for a title's version.
    pub async fn latest(&self, title_id: i64, event_type: HistoryEventType) -> Result<Option<HistoryRecord>> {
        let row = history::Entity::find()
            .filter(history::Column::TitleId.eq(title_id))
            .filter(history::Column::EventType.eq(event_type.as_str()))
            .order_by_desc(history::Column::Date)
            .one(self.db.conn())
            .await?;
        Ok(row.map(view))
    }

    /// Removes the records of titles that are no longer in the library: those of a title that
    /// is not among `known_titles` and is not in the library now either, which keeps the
    /// records of a title added after that list was made.
    pub async fn remove_orphans(&self, known_titles: &[i64]) -> Result<u64> {
        // Only the ids are read: the whole history of a large library is gigabytes.
        let recorded: Vec<i64> = history::Entity::find()
            .select_only()
            .column(history::Column::TitleId)
            .filter(history::Column::TitleId.is_not_null())
            .distinct()
            .into_tuple()
            .all(self.db.conn())
            .await?;
        let known: std::collections::HashSet<i64> = known_titles.iter().copied().collect();
        let orphans: Vec<i64> = recorded.into_iter().filter(|id| !known.contains(id)).collect();
        let mut removed = 0;
        for chunk in orphans.chunks(500) {
            let titles = Query::select().column(title::Column::Id).from(title::Entity).to_owned();
            removed += history::Entity::delete_many()
                .filter(history::Column::TitleId.is_in(chunk.iter().copied()))
                .filter(history::Column::TitleId.not_in_subquery(titles))
                .exec(self.db.conn())
                .await?
                .rows_affected;
        }
        if removed > 0 {
            self.events.publish(HISTORY_RESOURCE, Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(removed)
    }

    /// Removes the records older than a moment.
    pub async fn remove_before(&self, before: DateTime<Utc>) -> Result<u64> {
        let removed = history::Entity::delete_many()
            .filter(history::Column::Date.lt(before))
            .exec(self.db.conn())
            .await?;
        if removed.rows_affected > 0 {
            self.events.publish(HISTORY_RESOURCE, Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(removed.rows_affected)
    }
}
