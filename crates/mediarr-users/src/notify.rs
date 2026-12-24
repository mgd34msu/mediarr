//! Notifications: raised on the event bus as the resource `notification` for the interface,
//! with whom they are for, and announced as a [`RequestNotice`] for the notification services
//! to deliver: to the installation's channels, and to each user the way they chose.

use std::collections::BTreeMap;

use mediarr_core::Action;
use mediarr_core::announce::{
    Body, NoticeComment, NoticeField, NoticeIssue, NoticeMedia, NoticeRecipient, NoticeRequest, NoticeUser,
    RecipientRole, RequestNotice,
};
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use mediarr_mediaservers::model::{MediaServerKind, MediaServerPresence};

use crate::entity::{request as media_request, user};
use crate::model::{
    IssueCommentView, IssueView, MediaRequestStatus, MediaRequestView, NotificationEvent, NotificationType,
    USER_AGENTS, UserBrief, UserNotificationSettings,
};
use crate::permissions as p;
use crate::service::Users;

/// The resource notifications are raised as.
pub const NOTIFICATION_EVENT: &str = "notification";

fn year(year: Option<i32>) -> String {
    year.map(|y| format!(" ({y})")).unwrap_or_default()
}

fn what(request: &MediaRequestView) -> String {
    let mut parts = Vec::new();
    if request.is_4k {
        parts.push("4K".to_string());
    }
    if !request.whole && !request.items.is_empty() {
        let names: Vec<String> = request.items.iter().map(|i| i.name.clone()).collect();
        parts.push(names.join(", "));
    }
    if parts.is_empty() { String::new() } else { format!(" [{}]", parts.join(" · ")) }
}

/// Whether `settings` take `kind` by the way of delivery `agent`.
pub fn wants(settings: &UserNotificationSettings, agent: &str, kind: NotificationType) -> bool {
    if let Some(types) = settings.agent_types.get(agent) {
        return kind == NotificationType::TestNotification || types.contains(&kind);
    }
    let reachable = match agent {
        "email" => true,
        "webpush" => settings.web_push,
        "discord" => {
            settings.discord_id.as_deref().is_some_and(|d| !d.trim().is_empty())
                || !settings.discord_ids.is_empty()
        }
        "telegram" => settings.telegram_chat_id.as_deref().is_some_and(|c| !c.trim().is_empty()),
        "pushover" => settings.pushover_user_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
        "pushbullet" => settings.pushbullet_access_token.as_deref().is_some_and(|k| !k.trim().is_empty()),
        _ => false,
    };
    reachable && kind.chosen_in(&settings.types)
}

fn filled(value: &Option<String>) -> Option<String> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

/// The Discord ids of a user, each once.
fn discord_ids(settings: &UserNotificationSettings) -> Vec<String> {
    let mut ids: Vec<String> = filled(&settings.discord_id).into_iter().collect();
    for id in &settings.discord_ids {
        let id = id.trim();
        if !id.is_empty() && !ids.iter().any(|d| d == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

fn notice_user(row: &user::Model) -> NoticeUser {
    let settings = Users::preferences_of(row).notifications;
    NoticeUser {
        username: row.username.clone(),
        display_name: row
            .display_name
            .clone()
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| row.username.clone()),
        email: row.email.clone(),
        avatar: row.avatar.clone(),
        discord_ids: discord_ids(&settings),
        telegram_chat_id: filled(&settings.telegram_chat_id),
        media_server_user_id: row.media_server_user_id.clone(),
        ..brief_user(&Users::brief_of(row))
    }
}

/// A user of whom no more is known than their name. The picture of a brief is left out: it is
/// served to those who are signed in here, and a notice is read elsewhere.
fn brief_user(brief: &UserBrief) -> NoticeUser {
    NoticeUser {
        id: brief.id,
        username: brief.display_name.clone(),
        display_name: brief.display_name.clone(),
        ..NoticeUser::default()
    }
}

/// A user as a notice is delivered to them, when they want it any way at all.
pub fn recipient(row: &user::Model, role: RecipientRole, kind: NotificationType) -> Option<NoticeRecipient> {
    let settings = Users::preferences_of(row).notifications;
    let agents: Vec<String> =
        USER_AGENTS.iter().filter(|agent| wants(&settings, agent, kind)).map(|a| a.to_string()).collect();
    if agents.is_empty() {
        return None;
    }
    Some(NoticeRecipient {
        user: notice_user(row),
        role,
        agents,
        email: filled(&settings.email).or_else(|| filled(&row.email)),
        pgp_key: filled(&settings.pgp_key),
        discord_ids: discord_ids(&settings),
        telegram_chat_id: filled(&settings.telegram_chat_id),
        telegram_thread_id: filled(&settings.telegram_thread_id),
        telegram_silent: settings.telegram_silent,
        pushover_user_key: filled(&settings.pushover_user_key),
        pushover_application_token: filled(&settings.pushover_application_token),
        pushover_sound: filled(&settings.pushover_sound),
        pushbullet_access_token: filled(&settings.pushbullet_access_token),
    })
}

/// How much of the title there is, as a request's state says it.
fn media_status(status: MediaRequestStatus) -> &'static str {
    match status {
        MediaRequestStatus::Pending => "pending",
        MediaRequestStatus::Approved => "processing",
        MediaRequestStatus::PartiallyAvailable => "partiallyAvailable",
        MediaRequestStatus::Available => "available",
        MediaRequestStatus::Declined | MediaRequestStatus::Failed => "unknown",
        MediaRequestStatus::Deleted => "deleted",
    }
}

fn id_of(ids: &BTreeMap<String, String>, key: &str) -> Option<i64> {
    ids.get(key).and_then(|v| v.parse().ok())
}

fn request_media(request: &MediaRequestView) -> NoticeMedia {
    let status = media_status(request.status).to_string();
    NoticeMedia {
        media_type: request.media_type.clone(),
        foreign_id: request.foreign_id.clone(),
        tmdb_id: id_of(&request.ids, "tmdb"),
        tvdb_id: id_of(&request.ids, "tvdb"),
        imdb_id: request.ids.get("imdb").cloned(),
        title: request.title.clone(),
        year: request.year,
        overview: None,
        status: if request.is_4k { "unknown".into() } else { status.clone() },
        status_4k: if request.is_4k { status } else { "unknown".into() },
        ..NoticeMedia::default()
    }
}

/// The page of the interface a title is shown on.
fn title_link(media_type: &str, source: &str, foreign_id: &str) -> String {
    format!("/discover/title/{media_type}/{foreign_id}?source={source}")
}

impl Users {
    /// Those of `managers` and `users` who want to hear of `kind`, each once, leaving out
    /// `except` (who did it) and the disabled.
    async fn recipients(
        &self,
        managers: Vec<i64>,
        users: Vec<i64>,
        kind: NotificationType,
        except: &[i64],
    ) -> Vec<NoticeRecipient> {
        let mut ids: Vec<i64> = managers.iter().chain(users.iter()).copied().collect();
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| !except.contains(id));
        if ids.is_empty() {
            return Vec::new();
        }
        let Ok(rows) = user::Entity::find().filter(user::Column::Id.is_in(ids)).all(self.conn()).await else {
            return Vec::new();
        };
        rows.iter()
            .filter(|row| !row.disabled)
            .filter_map(|row| {
                let role = if users.contains(&row.id) { RecipientRole::User } else { RecipientRole::Manager };
                recipient(row, role, kind)
            })
            .collect()
    }

    async fn notice_user_of(&self, brief: &UserBrief) -> NoticeUser {
        match user::Entity::find_by_id(brief.id).one(self.conn()).await {
            Ok(Some(row)) => notice_user(&row),
            _ => brief_user(brief),
        }
    }

    /// `media` with what the media servers know the title of `ids` by.
    async fn as_on_servers(&self, media: NoticeMedia, ids: &BTreeMap<String, String>) -> NoticeMedia {
        let Ok(kind) = self.kind_of(&media.media_type) else { return media };
        let presence = match self.presence_of(kind, ids).await {
            Ok(presence) => presence,
            Err(error) => {
                tracing::debug!(%error, "what the media servers have is not known");
                return media;
            }
        };
        let find = |plex: bool, form: fn(&MediaServerPresence) -> bool| {
            presence
                .iter()
                .find(|p| (p.kind == MediaServerKind::Plex) == plex && form(p))
                .map(|p| p.external_id.clone())
        };
        NoticeMedia {
            plex_rating_key: find(true, |p| p.has_standard),
            plex_rating_key_4k: find(true, |p| p.is_4k),
            jellyfin_media_id: find(false, |p| p.has_standard).or_else(|| find(false, |p| p.is_4k)),
            ..media
        }
    }

    async fn pending_count(&self) -> Option<u64> {
        media_request::Entity::find()
            .filter(media_request::Column::Status.eq(MediaRequestStatus::Pending.as_str()))
            .count(self.conn())
            .await
            .ok()
    }

    fn raise(&self, event: NotificationEvent, notice: RequestNotice) {
        if notice.recipients.is_empty() && event.recipients.is_empty() {
            tracing::debug!(kind = ?event.kind, subject = %event.subject, "notification for the services only");
        }
        if !event.recipients.is_empty() {
            self.core().events().publish(NOTIFICATION_EVENT, Action::Created, None, &event);
        }
        self.core().events().announce(Body::Request { notice });
    }

    pub(crate) async fn notify_request(&self, kind: NotificationType, request: &MediaRequestView) {
        let managers = self.holders(&[p::MANAGE_REQUESTS]).await.unwrap_or_default();
        let requester = request.requested_by.id;
        let title = format!("{}{}{}", request.title, year(request.year), what(request));
        let by = &request.requested_by.display_name;
        let modifier = request.modified_by.as_ref().map(|m| m.id);
        // Who made the request for someone else, or the requester, is not told of their own act.
        let actor = modifier.unwrap_or(requester);
        let (subject, message, managers, users, except) = match kind {
            NotificationType::RequestPending => (
                format!("New request: {title}"),
                format!("{by} requested {title}. It is waiting for approval."),
                managers,
                vec![],
                vec![requester],
            ),
            NotificationType::RequestAutoRequested => (
                format!("Requested from a watchlist: {title}"),
                format!("{title} was requested for {by} from their watchlist."),
                // Only they are told: who manages requests hears of the request itself.
                vec![],
                vec![requester],
                vec![],
            ),
            NotificationType::RequestAutoApproved => (
                format!("Request approved automatically: {title}"),
                format!("{by} requested {title}; it was approved automatically."),
                managers,
                vec![],
                vec![requester, actor],
            ),
            NotificationType::RequestApproved => (
                format!("Request approved: {title}"),
                format!("Your request for {title} was approved."),
                vec![],
                vec![requester],
                modifier.filter(|m| *m != requester).into_iter().collect(),
            ),
            NotificationType::RequestDeclined => (
                format!("Request declined: {title}"),
                match &request.decline_reason {
                    Some(reason) => format!("Your request for {title} was declined: {reason}"),
                    None => format!("Your request for {title} was declined."),
                },
                vec![],
                vec![requester],
                modifier.filter(|m| *m != requester).into_iter().collect(),
            ),
            NotificationType::RequestAvailable => (
                format!("Now available: {title}"),
                format!("{title}, which you requested, is now available."),
                vec![],
                vec![requester],
                vec![],
            ),
            NotificationType::RequestFailed => (
                format!("Request failed: {title}"),
                format!(
                    "The request of {by} for {title} could not be added to the library: {}",
                    request.note.clone().unwrap_or_else(|| "no reason was given".into())
                ),
                managers,
                vec![requester],
                vec![],
            ),
            _ => return,
        };
        let recipients = self.recipients(managers, users, kind, &except).await;
        let mut extra = vec![NoticeField { name: "Requested By".into(), value: by.clone() }];
        let status = match request.status {
            MediaRequestStatus::Pending => "Pending Approval",
            MediaRequestStatus::Approved => "Processing",
            MediaRequestStatus::Declined => "Declined",
            MediaRequestStatus::Failed => "Failed",
            MediaRequestStatus::PartiallyAvailable => "Partially Available",
            MediaRequestStatus::Available => "Available",
            MediaRequestStatus::Deleted => "Deleted",
        };
        extra.push(NoticeField { name: "Request Status".into(), value: status.into() });
        if !request.whole && !request.items.is_empty() {
            let label = if request.items.iter().all(|i| i.kind == "season") {
                "Requested Seasons"
            } else {
                "Requested"
            };
            let names: Vec<String> = request.items.iter().map(|i| i.name.clone()).collect();
            extra.push(NoticeField { name: label.into(), value: names.join(", ") });
        }
        if let Some(reason) =
            request.decline_reason.as_ref().filter(|_| kind == NotificationType::RequestDeclined)
        {
            extra.push(NoticeField { name: "Reason".into(), value: reason.clone() });
        }
        let requested_by = self.notice_user_of(&request.requested_by).await;
        let modified_by = match &request.modified_by {
            Some(m) => Some(self.notice_user_of(m).await),
            None => None,
        };
        let pending_requests =
            if kind == NotificationType::RequestPending { self.pending_count().await } else { None };
        let notice = RequestNotice {
            event: kind,
            subject: subject.clone(),
            message: message.clone(),
            image: request.poster.clone(),
            link: Some(title_link(&request.media_type, &request.source, &request.foreign_id)),
            media: Some(self.as_on_servers(request_media(request), &request.ids).await),
            request: Some(NoticeRequest {
                id: request.id,
                requested_by,
                modified_by,
                is_4k: request.is_4k,
                items: if request.whole {
                    Vec::new()
                } else {
                    request.items.iter().map(|i| i.name.clone()).collect()
                },
                status: request.status.as_str().into(),
            }),
            issue: None,
            comment: None,
            extra,
            pending_requests,
            recipients,
        };
        let event = NotificationEvent {
            kind,
            subject,
            message,
            image: request.poster.clone(),
            recipients: notice.recipients.iter().map(|r| r.user.id).collect(),
            request: Some(request.clone()),
            issue: None,
            comment: None,
        };
        self.raise(event, notice);
    }

    pub(crate) async fn notify_issue(
        &self,
        kind: NotificationType,
        issue: &IssueView,
        comment: Option<&IssueCommentView>,
        actor: i64,
    ) {
        let managers = self.holders(&[p::MANAGE_ISSUES]).await.unwrap_or_default();
        let reporter = issue.created_by.id;
        let place = match (issue.season, issue.episode) {
            (Some(season), Some(episode)) => format!(" S{season:02}E{episode:02}"),
            (Some(season), None) => format!(" season {season}"),
            _ => String::new(),
        };
        let title = format!("{}{place}", issue.title);
        let kind_name = issue.kind.as_str();
        let (subject, message, managers, users) = match kind {
            NotificationType::IssueCreated => (
                format!("New {kind_name} issue: {title}"),
                format!(
                    "{} reported a {kind_name} issue with {title}: {}",
                    issue.created_by.display_name,
                    issue.comments.first().map(|c| c.message.clone()).unwrap_or_default()
                ),
                managers,
                vec![],
            ),
            NotificationType::IssueComment => {
                let mut users = vec![reporter];
                users.extend(issue.comments.iter().map(|c| c.user.id));
                (
                    format!("New comment on the {kind_name} issue with {title}"),
                    comment.map(|c| format!("{}: {}", c.user.display_name, c.message)).unwrap_or_default(),
                    managers,
                    users,
                )
            }
            NotificationType::IssueResolved => (
                format!("Issue resolved: {title}"),
                format!("The {kind_name} issue with {title} was resolved."),
                managers,
                vec![reporter],
            ),
            NotificationType::IssueReopened => (
                format!("Issue reopened: {title}"),
                format!("The {kind_name} issue with {title} was reopened."),
                managers,
                vec![reporter],
            ),
            _ => return,
        };
        let recipients = self.recipients(managers, users, kind, &[actor]).await;
        let reported_by = self.notice_user_of(&issue.created_by).await;
        let modified_by = match &issue.modified_by {
            Some(m) => Some(self.notice_user_of(m).await),
            None => None,
        };
        let mut extra = vec![
            NoticeField { name: "Reported By".into(), value: issue.created_by.display_name.clone() },
            NoticeField { name: "Issue Type".into(), value: capitalised(kind_name) },
            NoticeField { name: "Issue Status".into(), value: capitalised(issue.status.as_str()) },
        ];
        if let Some(season) = issue.season {
            extra.push(NoticeField { name: "Affected Season".into(), value: season.to_string() });
        }
        if let Some(episode) = issue.episode {
            extra.push(NoticeField { name: "Affected Episode".into(), value: episode.to_string() });
        }
        let notice_comment = match comment {
            Some(c) => {
                Some(NoticeComment { user: self.notice_user_of(&c.user).await, message: c.message.clone() })
            }
            None => None,
        };
        let ids = BTreeMap::from([(issue.source.clone(), issue.foreign_id.clone())]);
        let media = NoticeMedia {
            media_type: issue.media_type.clone(),
            foreign_id: issue.foreign_id.clone(),
            tmdb_id: id_of(&ids, "tmdb"),
            tvdb_id: id_of(&ids, "tvdb"),
            title: issue.title.clone(),
            status: if issue.is_4k { "unknown".into() } else { "available".into() },
            status_4k: if issue.is_4k { "available".into() } else { "unknown".into() },
            ..NoticeMedia::default()
        };
        let media = self.as_on_servers(media, &ids).await;
        let notice = RequestNotice {
            event: kind,
            subject: subject.clone(),
            message: message.clone(),
            image: issue.poster.clone(),
            link: Some(format!("/issues/{}", issue.id)),
            media: Some(media),
            request: None,
            issue: Some(NoticeIssue {
                id: issue.id,
                kind: kind_name.into(),
                status: issue.status.as_str().into(),
                reported_by,
                modified_by,
                season: issue.season,
                episode: issue.episode,
                message: issue.comments.first().map(|c| c.message.clone()).unwrap_or_default(),
            }),
            comment: notice_comment,
            extra,
            pending_requests: None,
            recipients,
        };
        let event = NotificationEvent {
            kind,
            subject,
            message,
            image: issue.poster.clone(),
            recipients: notice.recipients.iter().map(|r| r.user.id).collect(),
            request: None,
            issue: Some(issue.clone()),
            comment: comment.cloned(),
        };
        self.raise(event, notice);
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

impl Users {
    /// Whoever tries the settings of a notification service, as the test notice is sent to
    /// them: with every way they set up to be reached.
    pub async fn test_recipient(&self, user_id: i64) -> Option<NoticeRecipient> {
        let row = user::Entity::find_by_id(user_id).one(self.conn()).await.ok()??;
        recipient(&row, RecipientRole::Manager, NotificationType::TestNotification).or_else(|| {
            Some(NoticeRecipient {
                user: notice_user(&row),
                role: RecipientRole::Manager,
                ..NoticeRecipient::default()
            })
        })
    }
}
