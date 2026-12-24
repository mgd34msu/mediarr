//! The notifications: what is stored, what is sent to whom, and how each target is doing.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_core::announce::{
    Announcement, AnnouncementKind, Body, NoticeRecipient, RequestNotice, TitleInfo,
};
use mediarr_core::events::{Action, EventBus};
use mediarr_db::Db;
use serde_json::{Map, Value};
use tokio::sync::mpsc;

use crate::error::{Error, Result};
use crate::fields::{self, Field, MASK};
use crate::model::{Ctx, Kind};
use crate::store::{Checked, Store, Stored};
use crate::targets;
use crate::types::{ActionInput, Input, KindView, TestResult, Triggers, View};

/// The resource name of notifications in events.
pub const RESOURCE: &str = "notification";

/// How long one delivery may take.
const DELIVERY_TIME: Duration = Duration::from_secs(90);

#[derive(Debug)]
pub struct Parts {
    pub db: Db,
    pub events: EventBus,
    pub ctx: Ctx,
}

struct Inner {
    store: Store,
    events: EventBus,
    ctx: Ctx,
    started: DateTime<Utc>,
    /// One for each notification that renews its sign-in; see [`Notifications::held`].
    turns: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// The queue of each notification that was sent anything; see [`Notifications::worker`].
    queues: Mutex<HashMap<i64, mpsc::UnboundedSender<Queued>>>,
}

/// An announcement waiting to be sent through one notification.
struct Queued {
    /// When the notification was added: the id of a removed one may be given out again.
    created_at: DateTime<Utc>,
    announcement: Arc<Announcement>,
}

#[derive(Clone)]
pub struct Notifications {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Notifications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Notifications")
    }
}

/// Whether the triggers ask for announcements of this kind.
fn chosen(t: &Triggers, kind: AnnouncementKind) -> bool {
    match kind {
        AnnouncementKind::Grab => t.on_grab,
        AnnouncementKind::Download => t.on_download,
        AnnouncementKind::Upgrade => t.on_download && t.on_upgrade,
        AnnouncementKind::Rename => t.on_rename,
        AnnouncementKind::TitleAdded => t.on_title_added,
        AnnouncementKind::TitleDelete => t.on_title_delete,
        AnnouncementKind::FileDelete => t.on_file_delete,
        AnnouncementKind::FileDeleteForUpgrade => t.on_file_delete && t.on_file_delete_for_upgrade,
        AnnouncementKind::HealthIssue => t.on_health_issue,
        AnnouncementKind::HealthRestored => t.on_health_restored,
        AnnouncementKind::ApplicationUpdate => t.on_application_update,
        AnnouncementKind::ManualInteractionRequired => t.on_manual_interaction_required,
        AnnouncementKind::ImportComplete => t.on_import_complete,
        AnnouncementKind::SubtitleDownload => t.on_subtitle_download,
        AnnouncementKind::ItemDelete => t.on_item_delete,
        AnnouncementKind::Retag => t.on_retag,
        AnnouncementKind::DownloadFailure => t.on_download_failure,
        AnnouncementKind::ImportFailure => t.on_import_failure,
        AnnouncementKind::Maintenance => t.on_maintenance,
        AnnouncementKind::Request => t.on_request,
    }
}

/// Whether `stored` is to be told about `announcement`.
pub fn wanted(stored: &Stored, announcement: &Announcement) -> bool {
    let t: Triggers = stored.triggers();
    let kind = announcement.kind();
    if !chosen(&t, kind) {
        return false;
    }
    let Some(implementation) = targets::find(&stored.row.implementation) else { return false };
    if !implementation.supports(kind) {
        return false;
    }
    match &announcement.body {
        Body::HealthIssue { issue } | Body::HealthRestored { issue } => match issue.level.as_str() {
            "error" => true,
            "warning" => t.include_health_warnings,
            _ => false,
        },
        Body::ApplicationUpdate { .. } | Body::Maintenance { .. } => true,
        Body::Request { notice } => notice.event.chosen_in(&t.request_types),
        body => {
            let media_types = stored.media_types();
            let other = |title: &TitleInfo| !media_types.contains(&title.media_type);
            if !media_types.is_empty() && announcement.title().is_some_and(other) {
                return false;
            }
            let tags = stored.tags();
            if tags.is_empty() {
                return true;
            }
            let title = match body {
                Body::ManualInteractionRequired { title, .. } => title.as_ref(),
                _ => announcement.title(),
            };
            title.is_some_and(|t| t.tag_ids.iter().any(|id| tags.contains(id)))
        }
    }
}

/// Whether a kind changes something outside this application when it is told: a media
/// server's library, or a program it runs. In safe mode such kinds are not invoked at all.
pub fn changes_state(implementation: &str, settings: &Value) -> bool {
    match implementation {
        "CustomScript" | "PlexServer" | "MediaBrowser" | "Xbmc" | "SynologyIndexer" | "Subsonic" => true,
        "Apprise" => settings.get("mode").and_then(Value::as_str) == Some("cli"),
        "Email" => settings.get("pgpPrivateKey").and_then(Value::as_str).is_some_and(|k| !k.is_empty()),
        _ => false,
    }
}

/// Settings made from the defaults and what was given, without checking that they are
/// complete; for actions of the form, which are asked before the form is filled in.
fn lenient(fields: &[Field], given: &Value, stored: Option<&Value>) -> Value {
    let mut out = Map::new();
    for field in fields {
        let before = stored.and_then(|s| s.get(&field.key));
        let kept = || before.cloned().unwrap_or_else(|| field.default.clone());
        let value = match given.get(&field.key) {
            None | Some(Value::Null) => kept(),
            Some(Value::String(s)) if s == MASK => kept(),
            Some(value) if field.is_secret() => {
                field.restored(value.clone(), before).unwrap_or_else(|_| kept())
            }
            Some(value) => value.clone(),
        };
        out.insert(field.key.clone(), value);
    }
    Value::Object(out)
}

impl Notifications {
    pub fn new(parts: Parts) -> Self {
        Self {
            inner: Arc::new(Inner {
                store: Store::new(parts.db),
                events: parts.events,
                ctx: parts.ctx,
                started: mediarr_db::now(),
                turns: Mutex::default(),
                queues: Mutex::default(),
            }),
        }
    }

    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    pub fn started(&self) -> DateTime<Utc> {
        self.inner.started
    }

    pub fn ctx(&self) -> &Ctx {
        &self.inner.ctx
    }

    fn kind_of(&self, implementation: &str) -> Result<Kind> {
        targets::find(implementation)
            .ok_or_else(|| Error::invalid(format!("there is no kind of notification named {implementation}")))
    }

    fn fields_of(&self, kind: &Kind) -> Vec<Field> {
        (kind.fields)(&self.inner.ctx)
    }

    pub fn kinds(&self) -> Vec<KindView> {
        targets::KINDS
            .iter()
            .map(|kind| {
                let fields = self.fields_of(kind);
                let mut settings = Map::new();
                for field in &fields {
                    settings.insert(field.key.clone(), field.default.clone());
                }
                let defaults = serde_json::json!({
                    "settings": settings,
                    "triggers": Triggers::default(),
                });
                KindView {
                    id: kind.id.to_string(),
                    name: kind.name.to_string(),
                    link: kind.link.to_string(),
                    message: kind.message.map(str::to_string),
                    supports: kind.supports.to_vec(),
                    fields,
                    defaults,
                }
            })
            .collect()
    }

    fn view_of(&self, stored: &Stored) -> View {
        match targets::find(&stored.row.implementation) {
            Some(kind) => {
                let settings = fields::masked(&self.fields_of(&kind), &stored.row.settings);
                stored.view(kind.name, settings)
            }
            None => stored.view(&stored.row.implementation, Value::Object(Map::new())),
        }
    }

    pub async fn list(&self) -> Result<Vec<View>> {
        Ok(self.inner.store.all().await?.iter().map(|s| self.view_of(s)).collect())
    }

    pub async fn get(&self, id: i64) -> Result<View> {
        Ok(self.view_of(&self.inner.store.get(id).await?))
    }

    /// The stored notification, held for as long as the guard lives where its kind renews its
    /// own sign-in: two uses must not both spend the same token, and a change of the
    /// settings must not put the spent one back.
    async fn held(&self, id: i64) -> Result<(Stored, Option<tokio::sync::OwnedMutexGuard<()>>)> {
        let stored = self.inner.store.get(id).await?;
        if stored.row.implementation != targets::accounts::TRAKT.id {
            return Ok((stored, None));
        }
        let turn = self.inner.turns.lock().unwrap_or_else(|e| e.into_inner()).entry(id).or_default().clone();
        let turn = turn.lock_owned().await;
        // Read again: whoever had the turn may have renewed it.
        Ok((self.inner.store.get(id).await?, Some(turn)))
    }

    /// Checks `input` against its kind and the stored notification it replaces.
    fn prepare(&self, input: &Input, stored: Option<&Stored>) -> Result<(Kind, Checked)> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(Error::invalid("name must not be empty"));
        }
        if name.chars().count() > 200 {
            return Err(Error::invalid("name must not be longer than 200 characters"));
        }
        let kind = self.kind_of(&input.implementation)?;
        let settings =
            fields::complete(&self.fields_of(&kind), &input.settings, stored.map(|s| &s.row.settings))
                .map_err(|problems| Error::Invalid(problems.to_string()))?;
        let problems = (kind.validate)(&settings);
        if !problems.is_empty() {
            let said: Vec<String> =
                problems.iter().map(|(key, problem)| format!("{key} {problem}")).collect();
            return Err(Error::Invalid(said.join("; ")));
        }
        // Request notices go to each user's own address; everything else has only the
        // addresses of the settings to go to.
        let needs_recipients = kind.id == "Email"
            && ["to", "cc", "bcc"].iter().all(|key| fields::Cfg(settings.clone()).list(key).is_empty())
            && kind.supports.iter().any(|k| *k != AnnouncementKind::Request && chosen(&input.triggers, *k));
        if needs_recipients {
            return Err(Error::invalid(
                "to needs at least one address: only request notices go to the users' own addresses",
            ));
        }
        let mut tags = input.tags.clone();
        tags.sort_unstable();
        tags.dedup();
        let mut media_types = match (&input.media_types, stored) {
            (Some(given), _) => given.clone(),
            (None, Some(stored)) => stored.media_types(),
            (None, None) => Vec::new(),
        };
        media_types.sort_unstable();
        media_types.dedup();
        if let Some(given) = &input.media_types
            && let Some(unknown) =
                given.iter().find(|id| !self.inner.ctx.uses.iter().any(|(known, _)| known == *id))
        {
            return Err(Error::invalid(format!("there is no media type {unknown}")));
        }
        let checked = Checked {
            name,
            implementation: kind.id.to_string(),
            settings,
            triggers: input.triggers.clone(),
            tags,
            media_types,
        };
        Ok((kind, checked))
    }

    pub async fn create(&self, input: Input) -> Result<View> {
        self.inner.events.allow_change()?;
        let (_, checked) = self.prepare(&input, None)?;
        let id = self.inner.store.create(&checked).await?;
        let view = self.get(id).await?;
        self.inner.events.publish(RESOURCE, Action::Created, Some(id), &view);
        Ok(view)
    }

    pub async fn update(&self, id: i64, input: Input) -> Result<View> {
        self.inner.events.allow_change()?;
        let (stored, _turn) = self.held(id).await?;
        let (_, checked) = self.prepare(&input, Some(&stored))?;
        self.inner.store.update(id, &checked).await?;
        let view = self.get(id).await?;
        self.inner.events.publish(RESOURCE, Action::Updated, Some(id), &view);
        Ok(view)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.inner.store.delete(id).await?;
        self.inner.turns.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        self.inner.queues.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        self.inner.events.deleted(RESOURCE, id);
        Ok(())
    }

    /// Tries settings that were not saved (or are saved, when `id` is given and secrets are
    /// sent masked). What the target says is the result; what is wrong with the settings is
    /// an error.
    pub async fn test(
        &self,
        id: Option<i64>,
        input: Input,
        tester: Option<NoticeRecipient>,
    ) -> Result<TestResult> {
        let held = match id {
            Some(id) => Some(self.held(id).await?),
            None => None,
        };
        let stored = held.as_ref().map(|(stored, _)| stored);
        let (kind, checked) = self.prepare(&input, stored)?;
        self.refuse_in_safe_mode(kind.id, &checked.settings)?;
        let target = (kind.build)(&checked.settings)?;
        let notice = kind.supports(AnnouncementKind::Request)
            && (kind.id == crate::webpush::WEBPUSH.id || checked.triggers.on_request);
        let tried = self.tried(kind.id, &checked.settings, target.as_ref(), notice, tester).await;
        if let Some(stored) = stored {
            self.keep_changes(stored.row.id, target.as_ref()).await;
            // Only a test of what is saved says how the saved notification does.
            let saved =
                fields::complete(&self.fields_of(&kind), &stored.row.settings, Some(&stored.row.settings));
            if saved.is_ok_and(|saved| saved == checked.settings) {
                self.record_test(stored.row.id, kind.id, &tried).await;
            }
        }
        Ok(result_of(id, checked.name, tried.and_then(|rest| rest)))
    }

    pub async fn test_saved(&self, id: i64, tester: Option<NoticeRecipient>) -> Result<TestResult> {
        let (stored, _turn) = self.held(id).await?;
        let kind = self.kind_of(&stored.row.implementation)?;
        self.refuse_in_safe_mode(kind.id, &stored.row.settings)?;
        let target = (kind.build)(&stored.row.settings)?;
        let notice = kind.supports(AnnouncementKind::Request)
            && (kind.id == crate::webpush::WEBPUSH.id || stored.triggers().on_request);
        let tried = self.tried(kind.id, &stored.row.settings, target.as_ref(), notice, tester).await;
        self.keep_changes(id, target.as_ref()).await;
        self.record_test(id, kind.id, &tried).await;
        Ok(result_of(Some(id), stored.row.name, tried.and_then(|rest| rest)))
    }

    pub async fn test_all(&self) -> Result<Vec<TestResult>> {
        let all = self.inner.store.all().await?;
        let tests = all.iter().map(|stored| async move {
            let (stored, _turn) = match self.held(stored.row.id).await {
                Ok(held) => held,
                Err(error) => {
                    return result_of(Some(stored.row.id), stored.row.name.clone(), Err(error));
                }
            };
            let outcome = match self
                .kind_of(&stored.row.implementation)
                .and_then(|kind| (kind.build)(&stored.row.settings))
            {
                Ok(_)
                    if self.inner.ctx.fs.safe_mode()
                        && changes_state(&stored.row.implementation, &stored.row.settings) =>
                {
                    self.refuse_in_safe_mode(&stored.row.implementation, &stored.row.settings)
                }
                Ok(_) if stored.row.implementation == crate::webpush::WEBPUSH.id => Ok(()),
                Ok(target) => {
                    let implementation = &stored.row.implementation;
                    let tried =
                        self.tried(implementation, &stored.row.settings, target.as_ref(), false, None).await;
                    self.keep_changes(stored.row.id, target.as_ref()).await;
                    self.record_test(stored.row.id, implementation, &tried).await;
                    tried.and_then(|rest| rest)
                }
                Err(error) => Err(error),
            };
            result_of(Some(stored.row.id), stored.row.name.clone(), outcome)
        });
        Ok(futures_util::future::join_all(tests).await)
    }

    /// Runs an action of a kind's form: asking the service for choices, a step of signing in.
    pub async fn action(&self, name: &str, input: ActionInput) -> Result<Value> {
        let stored = match input.id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        let kind = self.kind_of(&input.implementation)?;
        let settings =
            lenient(&self.fields_of(&kind), &input.settings, stored.as_ref().map(|s| &s.row.settings));
        let target = (kind.build)(&settings)?;
        self.limited(target.action(&self.inner.ctx, name, &input.query)).await
    }

    /// Refuses, in safe mode, to try a kind that changes something outside this application.
    fn refuse_in_safe_mode(&self, implementation: &str, settings: &Value) -> Result<()> {
        if self.inner.ctx.fs.safe_mode() && changes_state(implementation, settings) {
            return Err(Error::Refused(format!(
                "safe mode: {implementation} changes a media server or runs a program, so it is not invoked"
            )));
        }
        Ok(())
    }

    /// Tries a target, with the test notice where `notice` says so. The outer outcome is that
    /// of the notification's own channel, the inner one that of the copy to whoever tries it.
    async fn tried(
        &self,
        implementation: &str,
        settings: &Value,
        target: &dyn crate::model::Target,
        notice: bool,
        tester: Option<NoticeRecipient>,
    ) -> Result<Result<()>> {
        let work = async {
            if notice {
                self.test_notice(implementation, settings, target, tester).await
            } else {
                target.test(&self.inner.ctx).await.map(Ok)
            }
        };
        if !target.keeps_its_own_time() {
            return self.limited(work).await;
        }
        // Someone waits for a test, so it is not given the time a delivery may take. A script
        // that needs longer is not broken for it.
        tokio::time::timeout(DELIVERY_TIME, work).await.unwrap_or_else(|_| {
            Err(Error::invalid(format!(
                "the script was still running after {} seconds and was stopped; a test waits no longer",
                DELIVERY_TIME.as_secs()
            )))
        })
    }

    /// Keeps the outcome of a test of saved settings: one that passed ends any leaving alone,
    /// and a failure of the target counts against it as a failed delivery does.
    async fn record_test(&self, id: i64, implementation: &str, tried: &Result<Result<()>>) {
        let recorded = match tried {
            Ok(Ok(())) => self.inner.store.clear_status(id).await,
            // The browsers of whoever tried it are not the channel of the notification.
            Err(error) if error.is_target_failure() && implementation != crate::webpush::WEBPUSH.id => self
                .inner
                .store
                .record_failure(id, &error.to_string(), self.inner.started)
                .await
                .map(|()| true),
            _ => Ok(false),
        };
        match recorded {
            Ok(true) => self.publish_update(id).await,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, notification = id, "the outcome of a test could not be recorded")
            }
        }
    }

    /// Sends the test notice of the request platform (upstream's `TEST_NOTIFICATION`): to the
    /// notification's own channel, and to whoever tries it the way they chose.
    async fn test_notice(
        &self,
        implementation: &str,
        settings: &Value,
        target: &dyn crate::model::Target,
        tester: Option<NoticeRecipient>,
    ) -> Result<Result<()>> {
        let ctx = &self.inner.ctx;
        let mut tester = tester;
        if implementation == crate::webpush::WEBPUSH.id {
            let Some(who) = tester.as_mut() else {
                return Err(Error::invalid(
                    "Web Push is tried by someone signed in: it goes to their own browsers",
                ));
            };
            if !who.wants("webpush") {
                who.agents.push("webpush".into());
            }
        }
        let notice = crate::request::test_notice(ctx, tester.clone());
        let announcement = Announcement::new(Body::Request { notice: notice.clone() });
        target.send(ctx, &announcement).await?;
        if let Some(who) = tester
            && let Some(personal) = crate::request::personal_settings(implementation, settings, &who)
            && let Some(kind) = targets::find(implementation)
        {
            let one = Announcement::new(Body::Request { notice: crate::request::for_one(&notice, &who) });
            return Ok(match (kind.build)(&personal) {
                Ok(target) => target.send(ctx, &one).await,
                Err(error) => Err(error),
            });
        }
        Ok(Ok(()))
    }

    async fn limited<T>(&self, work: impl std::future::Future<Output = Result<T>>) -> Result<T> {
        match tokio::time::timeout(DELIVERY_TIME, work).await {
            Ok(result) => result,
            Err(_) => Err(Error::Unreachable {
                service: "the service".into(),
                message: "it did not answer in time".into(),
            }),
        }
    }

    async fn keep_changes(&self, id: i64, target: &dyn crate::model::Target) {
        if let Some(renewal) = target.renewal()
            && let Err(error) = self.inner.store.store_renewal(id, &renewal).await
        {
            tracing::warn!(%error, notification = id, "the sign-in a notification renewed could not be stored");
        }
    }

    /// Puts `announcement` in the queue of every notification that wants it.
    async fn hand_out(&self, announcement: Arc<Announcement>) {
        let stored = match self.inner.store.all().await {
            Ok(stored) => stored,
            Err(error) => {
                tracing::warn!(%error, "notifications could not be read");
                return;
            }
        };
        let due: Vec<&Stored> = stored.iter().filter(|s| wanted(s, &announcement)).collect();
        if self.inner.ctx.fs.safe_mode() {
            if !due.is_empty() {
                tracing::info!(kind = announcement.kind().as_str(), "safe mode: notifications are not sent");
            }
            return;
        }
        let mut queues = self.inner.queues.lock().unwrap_or_else(|e| e.into_inner());
        for stored in due {
            let id = stored.row.id;
            let queued = Queued { created_at: stored.row.created_at, announcement: announcement.clone() };
            let queue = queues.entry(id).or_insert_with(|| self.worker(id));
            // A worker that is gone, which only a panic in a target does, is replaced.
            if let Err(unsent) = queue.send(queued) {
                let queue = self.worker(id);
                let _ = queue.send(unsent.0);
                queues.insert(id, queue);
            }
        }
    }

    /// The queue of one notification, sent from one message at a time in the order they were
    /// put in: services limit how fast they are written to, and a slow one holds up nobody
    /// but itself.
    fn worker(&self, id: i64) -> mpsc::UnboundedSender<Queued> {
        let (queue, mut queued) = mpsc::unbounded_channel::<Queued>();
        let service = self.clone();
        tokio::spawn(async move {
            while let Some(queued) = queued.recv().await {
                service.deliver(id, &queued).await;
            }
        });
        queue
    }

    /// Sends what was queued, as the notification is by now: it may have been changed,
    /// removed or left alone while the message waited.
    async fn deliver(&self, id: i64, queued: &Queued) {
        let (stored, _turn) = match self.held(id).await {
            Ok(held) => held,
            Err(Error::NotFound(_)) => return,
            Err(error) => {
                tracing::warn!(%error, notification = id, "a notification could not be read");
                return;
            }
        };
        if stored.row.created_at == queued.created_at
            && wanted(&stored, &queued.announcement)
            && !stored.blocked(mediarr_db::now())
            && !self.inner.ctx.fs.safe_mode()
        {
            self.deliver_to(&stored, &queued.announcement).await;
        }
    }

    /// Sends a request notice to each user it is for that the kind can reach one by one.
    /// What goes wrong with one user (a mailbox that refuses, a bot that was blocked) is only
    /// logged: it must not get the notification left alone for everyone. An error is returned
    /// when nobody got the notice and the fault lies with the service itself.
    async fn deliver_personal(&self, stored: &Stored, notice: &RequestNotice) -> Result<()> {
        let mut reached = false;
        let mut failed = None;
        let kind = self.kind_of(&stored.row.implementation)?;
        for recipient in &notice.recipients {
            let Some(settings) = crate::request::personal_settings(kind.id, &stored.row.settings, recipient)
            else {
                continue;
            };
            let one = Announcement::new(Body::Request { notice: crate::request::for_one(notice, recipient) });
            let outcome = match (kind.build)(&settings) {
                Ok(target) => self.limited(target.send(&self.inner.ctx, &one)).await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(()) => reached = true,
                Err(error) => {
                    tracing::warn!(notification = %stored.row.name, user = recipient.user.id, %error, "a request notice could not reach a user");
                    // No user can make a server unreachable, or a mail server refuse the
                    // credentials; a chat service refuses them for a user who blocked it.
                    let of_the_service = matches!(error, Error::Unreachable { .. })
                        || matches!(error, Error::Authentication { .. })
                            && crate::request::agent_of(kind.id) == Some("email");
                    if of_the_service {
                        failed = Some(error);
                    }
                }
            }
        }
        match failed {
            Some(error) if !reached => Err(error),
            _ => Ok(()),
        }
    }

    async fn deliver_to(&self, stored: &Stored, announcement: &Announcement) {
        let id = stored.row.id;
        let mut complaint = None;
        let outcome = match self
            .kind_of(&stored.row.implementation)
            .and_then(|kind| (kind.build)(&stored.row.settings))
        {
            Ok(target) => {
                let ctx = match &announcement.body {
                    Body::Request { .. } => self.inner.ctx.clone(),
                    _ => self.inner.ctx.limited_to(&stored.media_types()),
                };
                let send = target.send(&ctx, announcement);
                let outcome = if target.keeps_its_own_time() { send.await } else { self.limited(send).await };
                self.keep_changes(id, target.as_ref()).await;
                complaint = target.complaint();
                // Web Push has no channel of its own: each browser is one user's.
                let outcome = match outcome {
                    Err(error) if stored.row.implementation == crate::webpush::WEBPUSH.id => {
                        tracing::warn!(notification = %stored.row.name, %error, "a push message did not reach every browser");
                        Ok(())
                    }
                    outcome => outcome,
                };
                match &announcement.body {
                    Body::Request { notice } => {
                        let personal = self.deliver_personal(stored, notice).await;
                        outcome.and(personal)
                    }
                    _ => outcome,
                }
            }
            Err(error) => Err(error),
        };
        if outcome.is_ok()
            && let Some(said) = complaint
        {
            tracing::warn!(notification = %stored.row.name, error = %said, "a notification reported a problem");
            match self.inner.store.record_complaint(id, &said).await {
                Ok(()) => self.publish_update(id).await,
                Err(error) => tracing::warn!(%error, notification = id, "a problem could not be recorded"),
            }
            return;
        }
        match outcome {
            Ok(()) => match self.inner.store.record_success(id).await {
                Ok(true) => self.publish_update(id).await,
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, notification = id, "a success could not be recorded"),
            },
            Err(error) if error.is_target_failure() => {
                tracing::warn!(notification = %stored.row.name, %error, "a notification could not be sent");
                match self.inner.store.record_failure(id, &error.to_string(), self.inner.started).await {
                    Ok(()) => self.publish_update(id).await,
                    Err(db) => {
                        tracing::warn!(error = %db, notification = id, "a failure could not be recorded")
                    }
                }
            }
            Err(error) => {
                tracing::warn!(notification = %stored.row.name, %error, "a notification was not sent")
            }
        }
    }

    async fn publish_update(&self, id: i64) {
        if let Ok(view) = self.get(id).await {
            self.inner.events.publish(RESOURCE, Action::Updated, Some(id), &view);
        }
        self.inner.events.publish("health", Action::Sync, None, &Value::Null);
    }

    /// Starts handing announcements to the notifications.
    pub fn start(&self) {
        let service = self.clone();
        let mut announcements = self.inner.events.subscribe_announcements();
        let (heard, mut waiting) = mpsc::unbounded_channel();
        // Listening does nothing but listen, so that a burst is not lost while the database
        // is read.
        tokio::spawn(async move {
            loop {
                match announcements.recv().await {
                    Ok(announcement) => {
                        if heard.send(announcement).is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                        tracing::warn!(missed, "notifications fell behind and missed announcements");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        tokio::spawn(async move {
            while let Some(announcement) = waiting.recv().await {
                service.hand_out(announcement).await;
            }
        });
    }

    /// Whether a Web Push notification sends request notices, so that browsers are worth
    /// subscribing (upstream's `enablePushRegistration`).
    pub async fn web_push_enabled(&self) -> Result<bool> {
        Ok(self
            .inner
            .store
            .all()
            .await?
            .iter()
            .any(|s| s.row.implementation == crate::webpush::WEBPUSH.id && s.row.on_request))
    }

    /// The notification that sends account mail: the first that sends email, with a preference
    /// for one that also sends request notices (upstream's email agent).
    async fn mailer(&self) -> Result<Option<Stored>> {
        let now = mediarr_db::now();
        let mut senders: Vec<Stored> = self
            .inner
            .store
            .all()
            .await?
            .into_iter()
            .filter(|s| matches!(s.row.implementation.as_str(), "Email" | "MailGun" | "SendGrid"))
            .collect();
        // One that is being left alone is still tried when there is no other.
        senders.sort_by_key(|s| (s.blocked(now), !s.row.on_request, s.row.id));
        Ok(senders.into_iter().next())
    }

    /// Whether account mail can be sent (upstream's `emailEnabled`).
    pub async fn email_enabled(&self) -> Result<bool> {
        Ok(self.mailer().await?.is_some())
    }

    /// Mails one message to one address through the notification that sends account mail.
    pub async fn send_account_mail(&self, to: &str, subject: &str, text: &str) -> Result<()> {
        let Some(stored) = self.mailer().await? else {
            return Err(Error::invalid("no email notification is set up to send mail"));
        };
        let kind = self.kind_of(&stored.row.implementation)?;
        let mut settings = stored.row.settings.clone();
        if let Some(map) = settings.as_object_mut() {
            if kind.id == "Email" {
                map.insert("to".into(), serde_json::json!([to]));
                map.insert("cc".into(), serde_json::json!([]));
                map.insert("bcc".into(), serde_json::json!([]));
            } else {
                map.insert("recipients".into(), serde_json::json!([to]));
            }
            // Account mail is never encrypted to a key of the notification's own.
            map.insert("pgpKey".into(), serde_json::json!(""));
        }
        let target = (kind.build)(&settings)?;
        self.limited(target.mail_message(&self.inner.ctx, subject, text)).await
    }

    /// Names of the notifications that are being left alone, and how many there are.
    pub async fn blocked(&self) -> Result<(Vec<String>, usize)> {
        let all = self.inner.store.all().await?;
        let now = mediarr_db::now();
        let blocked = all.iter().filter(|s| s.blocked(now)).map(|s| s.row.name.clone()).collect();
        Ok((blocked, all.len()))
    }
}

/// The values of `query` a form action was given.
pub type Query = BTreeMap<String, String>;

fn result_of(id: Option<i64>, name: String, outcome: Result<()>) -> TestResult {
    TestResult { id, name, is_valid: outcome.is_ok(), error: outcome.err().map(|e| e.to_string()) }
}
