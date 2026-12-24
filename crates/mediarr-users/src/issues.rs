//! Issues: problems reported with what is available, talked over in comments, resolved and
//! reopened.

use std::collections::BTreeMap;

use mediarr_core::Action;
use mediarr_core::paging::Paging;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};

use crate::entity::{comment, issue};
use crate::error::{Error, Result};
use crate::media::default_source;
use crate::model::{
    IssueCommentInput, IssueCommentView, IssueCounts, IssueInput, IssueKind, IssuePage, IssueQuery,
    IssueStatus, IssueView, NotificationType,
};
use crate::permissions as p;
use crate::placement::library_title_by_ids;
use crate::service::{Identity, Users};

fn check_message(message: &str) -> Result<String> {
    let message = message.trim();
    if message.is_empty() || message.chars().count() > 10_000 {
        return Err(Error::invalid("a message is 1 to 10000 characters"));
    }
    mediarr_core::text::without_nul("a message", message)?;
    Ok(message.to_string())
}

impl Users {
    fn sees_all_issues(who: &Identity) -> bool {
        who.has_any(&[p::MANAGE_ISSUES, p::VIEW_ISSUES])
    }

    async fn issue_row(&self, id: i64) -> Result<issue::Model> {
        issue::Entity::find_by_id(id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("issue {id}")))
    }

    async fn issue_views(&self, rows: Vec<issue::Model>) -> Result<Vec<IssueView>> {
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let comments = comment::Entity::find()
            .filter(comment::Column::IssueId.is_in(ids))
            .order_by_asc(comment::Column::CreatedAt)
            .order_by_asc(comment::Column::Id)
            .all(self.conn())
            .await?;
        let people = self
            .briefs(
                rows.iter()
                    .flat_map(|r| [Some(r.created_by), r.modified_by])
                    .flatten()
                    .chain(comments.iter().map(|c| c.user_id))
                    .collect(),
            )
            .await?;
        let mut by_issue: BTreeMap<i64, Vec<IssueCommentView>> = BTreeMap::new();
        for row in comments {
            by_issue.entry(row.issue_id).or_default().push(IssueCommentView {
                id: row.id,
                user: people[&row.user_id].clone(),
                message: row.message,
                created_at: row.created_at,
                updated_at: row.updated_at,
            });
        }
        Ok(rows
            .into_iter()
            .map(|row| IssueView {
                id: row.id,
                comments: by_issue.remove(&row.id).unwrap_or_default(),
                created_by: people[&row.created_by].clone(),
                modified_by: row.modified_by.map(|id| people[&id].clone()),
                media_type: row.media_type,
                source: row.source,
                foreign_id: row.foreign_id,
                title: row.title,
                poster: row.poster,
                kind: IssueKind::parse(&row.issue_type),
                status: IssueStatus::parse(&row.status),
                season: row.season,
                episode: row.episode,
                is_4k: row.is_4k,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect())
    }

    async fn issue_view(&self, id: i64) -> Result<IssueView> {
        let row = self.issue_row(id).await?;
        Ok(self.issue_views(vec![row]).await?.remove(0))
    }

    pub async fn get_issue(&self, id: i64, who: &Identity) -> Result<IssueView> {
        let row = self.issue_row(id).await?;
        if row.created_by != who.id() && !Self::sees_all_issues(who) {
            return Err(Error::not_found(format!("issue {id}")));
        }
        Ok(self.issue_views(vec![row]).await?.remove(0))
    }

    pub async fn list_issues(&self, query: &IssueQuery, who: &Identity) -> Result<IssuePage> {
        let paging = Paging::new(query.page, if query.page_size == 0 { 20 } else { query.page_size })?;
        let mut select = issue::Entity::find();
        let only = if Self::sees_all_issues(who) { query.created_by } else { Some(who.id()) };
        if let Some(user_id) = only {
            select = select.filter(issue::Column::CreatedBy.eq(user_id));
        }
        if let Some(media_type) = query.media_type.as_deref().filter(|m| !m.is_empty()) {
            select = select.filter(issue::Column::MediaType.eq(media_type));
        }
        if let Some(foreign_id) = query.foreign_id.as_deref().filter(|m| !m.is_empty()) {
            select = select.filter(issue::Column::ForeignId.eq(foreign_id));
        }
        select = match query.filter.as_str() {
            "open" => select.filter(issue::Column::Status.eq("open")),
            "resolved" => select.filter(issue::Column::Status.eq("resolved")),
            _ => select,
        };
        let total = select.clone().count(self.conn()).await?;
        let rows = match query.sort.as_str() {
            "modified" => select.order_by_desc(issue::Column::UpdatedAt),
            _ => select.order_by_desc(issue::Column::CreatedAt),
        }
        .order_by_desc(issue::Column::Id)
        .offset(paging.offset())
        .limit(paging.page_size())
        .all(self.conn())
        .await?;
        Ok(IssuePage {
            page: paging.page(),
            page_size: paging.page_size(),
            total,
            records: self.issue_views(rows).await?,
        })
    }

    pub async fn issue_counts(&self, who: &Identity) -> Result<IssueCounts> {
        let mut select = issue::Entity::find();
        if !Self::sees_all_issues(who) {
            select = select.filter(issue::Column::CreatedBy.eq(who.id()));
        }
        let rows: Vec<(String, String)> = select
            .select_only()
            .column(issue::Column::Status)
            .column(issue::Column::IssueType)
            .into_tuple()
            .all(self.conn())
            .await?;
        let mut counts = IssueCounts::default();
        for (status, kind) in rows {
            counts.total += 1;
            match IssueStatus::parse(&status) {
                IssueStatus::Open => counts.open += 1,
                IssueStatus::Resolved => counts.resolved += 1,
            }
            match IssueKind::parse(&kind) {
                IssueKind::Video => counts.video += 1,
                IssueKind::Audio => counts.audio += 1,
                IssueKind::Subtitles => counts.subtitles += 1,
                IssueKind::Other => counts.other += 1,
            }
        }
        Ok(counts)
    }

    /// How many issues of a title are open.
    pub(crate) async fn open_issues(&self, media_type: &str, ids: &BTreeMap<String, String>) -> Result<u64> {
        let mut total = 0;
        for (scheme, id) in ids {
            total += issue::Entity::find()
                .filter(issue::Column::MediaType.eq(media_type))
                .filter(issue::Column::Source.eq(scheme.clone()))
                .filter(issue::Column::ForeignId.eq(id.clone()))
                .filter(issue::Column::Status.eq("open"))
                .count(self.conn())
                .await?;
        }
        Ok(total)
    }

    /// Reports a problem with a title that is available: in the library or on a media server.
    pub async fn create_issue(&self, input: IssueInput, who: &Identity) -> Result<IssueView> {
        self.core().events().allow_change()?;
        who.require(p::CREATE_ISSUES, "report issues")?;
        let message = check_message(&input.message)?;
        let kind = self.kind_of(&input.media_type)?;
        let source = input
            .source
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_source(kind).to_string());
        let (summary, _) = self.summary(&input.media_type, &source, input.foreign_id.trim()).await?;
        let in_library = library_title_by_ids(self, &input.media_type, kind, &summary.ids).await?.is_some();
        let on_server = !self.presence_of(kind, &summary.ids).await?.is_empty();
        if !in_library && !on_server {
            return Err(Error::conflict(format!(
                "{} is not available, so it has no issues to report",
                summary.title
            )));
        }
        if let Some(season) = input.season
            && kind == mediarr_metadata::Kind::Series
            && !summary.parts.iter().any(|part| part.number == Some(season))
        {
            return Err(Error::invalid(format!("{} has no season {season}", summary.title)));
        }
        let now = mediarr_db::now();
        let row = issue::ActiveModel {
            media_type: Set(input.media_type.clone()),
            source: Set(source),
            foreign_id: Set(input.foreign_id.trim().to_string()),
            title: Set(summary.title.chars().take(500).collect()),
            poster: Set(summary.poster.clone()),
            issue_type: Set(input.kind.as_str().into()),
            status: Set(IssueStatus::Open.as_str().into()),
            season: Set(input.season),
            episode: Set(input.season.and(input.episode)),
            is_4k: Set(input.is_4k),
            created_by: Set(who.id()),
            modified_by: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        let user_id = who.id();
        let message = &message;
        let id = self
            .core()
            .db()
            .write(|txn| {
                let row = row.clone();
                async move {
                    let saved = row.insert(&*txn).await?;
                    comment::ActiveModel {
                        issue_id: Set(saved.id),
                        user_id: Set(user_id),
                        message: Set(message.clone()),
                        created_at: Set(now),
                        updated_at: Set(now),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await?;
                    Ok::<_, Error>(saved.id)
                }
            })
            .await?;
        let view = self.issue_view(id).await?;
        self.core().events().publish("issue", Action::Created, Some(id), &view);
        self.notify_issue(NotificationType::IssueCreated, &view, None, who.id()).await;
        Ok(view)
    }

    pub async fn comment_issue(
        &self,
        id: i64,
        input: IssueCommentInput,
        who: &Identity,
    ) -> Result<IssueView> {
        self.core().events().allow_change()?;
        let message = check_message(&input.message)?;
        let row = self.issue_row(id).await?;
        if row.created_by != who.id() && !Self::sees_all_issues(who) {
            return Err(Error::not_found(format!("issue {id}")));
        }
        let now = mediarr_db::now();
        let saved = comment::ActiveModel {
            issue_id: Set(id),
            user_id: Set(who.id()),
            message: Set(message),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        let mut active: issue::ActiveModel = row.into();
        active.updated_at = Set(now);
        active.update(self.conn()).await?;
        let view = self.issue_view(id).await?;
        self.core().events().publish("issue", Action::Updated, Some(id), &view);
        let comment = view.comments.iter().find(|c| c.id == saved.id).cloned();
        self.notify_issue(NotificationType::IssueComment, &view, comment.as_ref(), who.id()).await;
        Ok(view)
    }

    pub async fn edit_comment(
        &self,
        comment_id: i64,
        input: IssueCommentInput,
        who: &Identity,
    ) -> Result<IssueView> {
        self.core().events().allow_change()?;
        let message = check_message(&input.message)?;
        let row = comment::Entity::find_by_id(comment_id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("comment {comment_id}")))?;
        if row.user_id != who.id() {
            return Err(Error::forbidden("you may only change your own comments"));
        }
        let issue_id = row.issue_id;
        let mut active: comment::ActiveModel = row.into();
        active.message = Set(message);
        active.updated_at = Set(mediarr_db::now());
        active.update(self.conn()).await?;
        let view = self.issue_view(issue_id).await?;
        self.core().events().publish("issue", Action::Updated, Some(issue_id), &view);
        Ok(view)
    }

    pub async fn delete_comment(&self, comment_id: i64, who: &Identity) -> Result<IssueView> {
        self.core().events().allow_change()?;
        let row = comment::Entity::find_by_id(comment_id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("comment {comment_id}")))?;
        if row.user_id != who.id() && !who.has(p::MANAGE_ISSUES) {
            return Err(Error::forbidden("you may only remove your own comments"));
        }
        let issue_id = row.issue_id;
        let first = comment::Entity::find()
            .filter(comment::Column::IssueId.eq(issue_id))
            .order_by_asc(comment::Column::Id)
            .one(self.conn())
            .await?
            .map(|c| c.id);
        if first == Some(comment_id) {
            return Err(Error::conflict(
                "the first comment says what the issue is; remove the issue instead",
            ));
        }
        comment::Entity::delete_by_id(comment_id).exec(self.conn()).await?;
        let view = self.issue_view(issue_id).await?;
        self.core().events().publish("issue", Action::Updated, Some(issue_id), &view);
        Ok(view)
    }

    /// Resolves or reopens an issue: those who manage issues any, the reporter their own.
    pub async fn set_issue_status(&self, id: i64, status: IssueStatus, who: &Identity) -> Result<IssueView> {
        self.core().events().allow_change()?;
        let row = self.issue_row(id).await?;
        if row.created_by != who.id() && !who.has(p::MANAGE_ISSUES) {
            return Err(Error::forbidden("you may not change this issue"));
        }
        if IssueStatus::parse(&row.status) == status {
            return self.issue_view(id).await;
        }
        let mut active: issue::ActiveModel = row.into();
        active.status = Set(status.as_str().into());
        active.modified_by = Set(Some(who.id()));
        active.updated_at = Set(mediarr_db::now());
        active.update(self.conn()).await?;
        let view = self.issue_view(id).await?;
        self.core().events().publish("issue", Action::Updated, Some(id), &view);
        let kind = match status {
            IssueStatus::Resolved => NotificationType::IssueResolved,
            IssueStatus::Open => NotificationType::IssueReopened,
        };
        self.notify_issue(kind, &view, None, who.id()).await;
        Ok(view)
    }

    pub async fn delete_issue(&self, id: i64, who: &Identity) -> Result<()> {
        self.core().events().allow_change()?;
        let row = self.issue_row(id).await?;
        if !who.has(p::MANAGE_ISSUES) {
            let others = comment::Entity::find()
                .filter(comment::Column::IssueId.eq(id))
                .filter(comment::Column::UserId.ne(who.id()))
                .count(self.conn())
                .await?;
            if row.created_by != who.id() || others > 0 {
                return Err(Error::forbidden(
                    "you may only remove your own issues that nobody else commented on",
                ));
            }
        }
        self.core()
            .db()
            .write(|txn| async move {
                comment::Entity::delete_many().filter(comment::Column::IssueId.eq(id)).exec(&*txn).await?;
                issue::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.core().events().deleted("issue", id);
        Ok(())
    }
}
