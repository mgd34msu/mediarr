//! Notifications: raised on the event bus as the resource `notification`, with whom they are
//! for, for the notification agents to deliver.

use mediarr_core::Action;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::entity::user;
use crate::model::{IssueCommentView, IssueView, MediaRequestView, NotificationEvent, NotificationType};
use crate::permissions as p;
use crate::service::Users;

/// The resource notifications are raised as.
pub const NOTIFICATION_EVENT: &str = "notification";

fn image_of(poster: &Option<String>) -> Option<String> {
    poster.clone()
}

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

impl Users {
    /// Keeps those who want to hear of `kind`.
    async fn wanting(&self, mut ids: Vec<i64>, kind: NotificationType, except: Option<i64>) -> Vec<i64> {
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| Some(*id) != except);
        let Ok(rows) = user::Entity::find().filter(user::Column::Id.is_in(ids)).all(self.conn()).await else {
            return Vec::new();
        };
        rows.into_iter()
            .filter(|row| !row.disabled)
            .filter(|row| {
                let types = Self::preferences_of(row).notifications.types;
                types.is_empty() || types.contains(&kind)
            })
            .map(|row| row.id)
            .collect()
    }

    fn raise(&self, event: NotificationEvent) {
        if event.recipients.is_empty() {
            return;
        }
        tracing::debug!(kind = ?event.kind, subject = %event.subject, recipients = event.recipients.len(), "notification");
        self.core().events().publish(NOTIFICATION_EVENT, Action::Created, None, &event);
    }

    pub(crate) async fn notify_request(&self, kind: NotificationType, request: &MediaRequestView) {
        let managers = self.holders(&[p::MANAGE_REQUESTS]).await.unwrap_or_default();
        let requester = request.requested_by.id;
        let title = format!("{}{}{}", request.title, year(request.year), what(request));
        let by = &request.requested_by.display_name;
        let (subject, message, recipients) = match kind {
            NotificationType::RequestPending => (
                format!("New request: {title}"),
                format!("{by} requested {title}. It is waiting for approval."),
                self.wanting(managers, kind, Some(requester)).await,
            ),
            NotificationType::RequestAutoRequested => (
                format!("Requested from a watchlist: {title}"),
                format!("{title} was requested for {by} from their watchlist."),
                self.wanting(managers, kind, Some(requester)).await,
            ),
            NotificationType::RequestAutoApproved => (
                format!("Request approved automatically: {title}"),
                format!("{by} requested {title}; it was approved automatically."),
                self.wanting(managers, kind, Some(requester)).await,
            ),
            NotificationType::RequestApproved => (
                format!("Request approved: {title}"),
                format!("Your request for {title} was approved."),
                self.wanting(vec![requester], kind, None).await,
            ),
            NotificationType::RequestDeclined => (
                format!("Request declined: {title}"),
                match &request.decline_reason {
                    Some(reason) => format!("Your request for {title} was declined: {reason}"),
                    None => format!("Your request for {title} was declined."),
                },
                self.wanting(vec![requester], kind, None).await,
            ),
            NotificationType::RequestAvailable => (
                format!("Now available: {title}"),
                format!("{title}, which you requested, is now available."),
                self.wanting(vec![requester], kind, None).await,
            ),
            NotificationType::RequestFailed => {
                let mut to = managers;
                to.push(requester);
                (
                    format!("Request failed: {title}"),
                    format!(
                        "The request of {by} for {title} could not be added to the library: {}",
                        request.note.clone().unwrap_or_else(|| "no reason was given".into())
                    ),
                    self.wanting(to, kind, None).await,
                )
            }
            _ => return,
        };
        self.raise(NotificationEvent {
            kind,
            subject,
            message,
            image: image_of(&request.poster),
            recipients,
            request: Some(request.clone()),
            issue: None,
            comment: None,
        });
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
        let (subject, message, to) = match kind {
            NotificationType::IssueCreated => (
                format!("New {kind_name} issue: {title}"),
                format!(
                    "{} reported a {kind_name} issue with {title}: {}",
                    issue.created_by.display_name,
                    issue.comments.first().map(|c| c.message.clone()).unwrap_or_default()
                ),
                managers,
            ),
            NotificationType::IssueComment => {
                let mut to = managers;
                to.push(reporter);
                to.extend(issue.comments.iter().map(|c| c.user.id));
                (
                    format!("New comment on the {kind_name} issue with {title}"),
                    comment.map(|c| format!("{}: {}", c.user.display_name, c.message)).unwrap_or_default(),
                    to,
                )
            }
            NotificationType::IssueResolved => (
                format!("Issue resolved: {title}"),
                format!("The {kind_name} issue with {title} was resolved."),
                vec![reporter],
            ),
            NotificationType::IssueReopened => (
                format!("Issue reopened: {title}"),
                format!("The {kind_name} issue with {title} was reopened."),
                {
                    let mut to = managers;
                    to.push(reporter);
                    to
                },
            ),
            _ => return,
        };
        let recipients = self.wanting(to, kind, Some(actor)).await;
        self.raise(NotificationEvent {
            kind,
            subject,
            message,
            image: image_of(&issue.poster),
            recipients,
            request: None,
            issue: Some(issue.clone()),
            comment: comment.cloned(),
        });
    }
}
