//! Pictures, kept in the data directory and served from there.
//!
//! A picture is asked for by the address a provider lists it under. The first time, it is
//! fetched through the application's HTTP client, within the rate limit of the provider the
//! host belongs to, and stored under `metadata/images` in the data directory. After that it
//! is served from the file. Only hosts that a provider declares as serving pictures are
//! fetched from, and only over https, so the address cannot be used to make the application
//! read anything else.
//!
//! Like Sonarr's media covers, a picture can be had at a smaller height: 500 or 250 pixels
//! (the sizes of posters and headshots), 360 or 180 (fanart and screenshots), 70 or 35
//! (banners). The copy keeps the proportions, is made the first time it is asked for and is
//! stored as JPEG of quality 92, or as PNG when the picture has transparency. A picture is
//! never made larger than it is.
//!
//! What a provider sends is many times the size of such a copy, and a library shows its
//! posters as copies only. So the original is stored only when somebody asked for the
//! picture at its own size, or when it is no higher than [`KEPT`]. Of every other picture a
//! copy of that height is stored in its place, which all smaller copies are made from.
//!
//! A stored picture is asked for again after thirty days, with its validators. When its
//! host cannot be reached, the stored one is served. When the pictures need more room than
//! the user allows, the originals of pictures that are shown as copies go first, then whole
//! pictures, the least recently used first.
//!
//! A page asks for many pictures at once, and a browser opens only a few connections to one
//! server: pictures that wait for their host hold up everything else the page needs. So a page
//! uses [`Gateway::image_soon`], which waits a moment at most. The picture is fetched on by a
//! task of its own and is there when the page asks again.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use image::ImageFormat;
use mediarr_db::sea_orm::sea_query::{Expr, Func, OnConflict};
use mediarr_db::sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use mediarr_http::{Request, StatusCode, Url};
use tokio::sync::{Semaphore, watch};

use crate::cache::Class;
use crate::entity::image as image_row;
use crate::error::{Error, Result};
use crate::fetch::{Runtime, retry_after};
use crate::gateway::Gateway;
use crate::pending::Pending;
use crate::settings::MetadataSettings;

/// The heights a picture can be had at, besides its own.
pub const HEIGHTS: [u32; 6] = [35, 70, 180, 250, 360, 500];
/// The height of the copy that is stored in place of an original.
const KEPT: u32 = 500;
/// How long a stored picture is served without asking its host again.
const LIFETIME: Duration = Duration::from_secs(30 * 24 * 3600);
/// A picture somebody asked for in this time is in use.
const IN_USE: chrono::TimeDelta = chrono::TimeDelta::days(7);
/// The largest picture that is fetched.
const LARGEST: usize = 32 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(60);
/// The longest a picture host that asks for quiet is left alone.
const LONGEST_REST: Duration = Duration::from_secs(3600);
/// The longest a page waits for a picture.
const PAGE_PATIENCE: Duration = Duration::from_secs(2);
/// After how long a page asks again for a picture that is on its way.
const ON_ITS_WAY: Duration = Duration::from_secs(3);
/// How long a picture whose host did not answer is not asked for again for a page, and how long
/// no page waits for hosts that were slow or did not answer.
pub(crate) const SILENCE: Duration = Duration::from_secs(10);
/// How many pictures have to fail, with no answer in between, before no page waits for their
/// hosts. A provider spreads its pictures over many servers, so one that fails says little.
const FAILURES_IN_A_ROW: usize = 3;
/// The most pictures fetched for pages at once from hosts that no page waits for, without those
/// whose host has gone silent.
const MOST_AT_ONCE: usize = 20;
/// The most of them with those whose host has gone silent.
const MOST_ON_THEIR_WAY: usize = 100;
/// How many large pictures are made smaller at once. A poster needs more than 30 MB of memory
/// meanwhile, and all that a silent host owes arrive together when it answers again.
const RESIZED_AT_ONCE: usize = 4;
/// The file name extensions a resized copy can have.
const COPIES: [&str; 2] = ["jpg", "png"];

/// What is going on with pictures and their files.
#[derive(Debug, Default)]
pub(crate) struct Fetching {
    /// The pictures on their way from their hosts.
    asked: Pending<Result<image_row::Model>>,
    /// Addresses whose host has no picture, and until when that is believed.
    absent: Mutex<HashMap<String, Instant>>,
    /// Addresses whose host did not answer, and until when they are left alone.
    failed: Mutex<HashMap<String, Instant>>,
    /// The pictures whose files somebody reads or changes, or waits to.
    turns: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    /// The pictures that tasks of their own fetch for pages, by address.
    carried: Mutex<HashMap<String, Carried>>,
    /// How the picture hosts of each provider have been answering.
    hosts: Mutex<HashMap<&'static str, Host>>,
}

/// What became of a picture that a task fetches: nothing yet, stored, or why not.
type Outcome = watch::Receiver<Option<Result<()>>>;

#[derive(Debug)]
struct Carried {
    provider: &'static str,
    outcome: Outcome,
    /// When its host was asked for it, or last sent a part of it. None while nothing is expected
    /// of the host: before it is asked, and once the picture is here.
    last_sign: Option<Instant>,
}

impl Carried {
    /// Whether its host has gone silent: nothing came for as long as a page waits before it asks
    /// again. The address does not say which of a provider's servers a picture comes from, so
    /// pictures of one that is down would otherwise keep those of the others out until they are
    /// given up.
    fn is_silent(&self) -> bool {
        self.last_sign.is_some_and(|sign| sign.elapsed() >= ON_ITS_WAY)
    }
}

/// How long to go easy on the picture hosts of a provider. Any answer of theirs ends it.
#[derive(Debug, Default, Clone, Copy)]
struct Host {
    /// They take longer than a page waits, or do not answer: no page waits for them until then.
    /// Their pictures are fetched all the same, a few at a time, or those of a host that is well
    /// would never come when they are asked for after those of one that is not.
    slow_until: Option<Instant>,
    /// How many pictures failed since the last answer.
    failures: usize,
}

impl Host {
    fn is_slow(&self) -> bool {
        self.slow_until.is_some_and(|until| until > Instant::now())
    }
}

impl Fetching {
    /// The turn to read or change the stored files of the picture at `url`, until dropped: a
    /// file must not go away between being found and being read.
    async fn turn(&self, url: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = {
            let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
            turns.retain(|_, turn| turn.strong_count() > 0);
            match turns.get(url).and_then(Weak::upgrade) {
                Some(turn) => turn,
                None => {
                    let turn = Arc::new(tokio::sync::Mutex::new(()));
                    turns.insert(url.to_string(), Arc::downgrade(&turn));
                    turn
                }
            }
        };
        turn.lock_owned().await
    }

    fn is_absent(&self, url: &str) -> bool {
        let absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        absent.get(url).is_some_and(|until| *until > Instant::now())
    }

    fn note_absent(&self, url: &str) {
        let mut absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        absent.retain(|_, until| *until > now);
        absent.insert(url.to_string(), now + Class::Artwork.lifetime_of_absence());
    }

    fn forget_absences(&self) {
        self.absent.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn host(&self, provider: &'static str) -> Host {
        self.hosts.lock().unwrap_or_else(|e| e.into_inner()).get(provider).copied().unwrap_or_default()
    }

    /// Notes the last sign of the host of the picture at `url`, see [`Carried::last_sign`].
    fn note_sign(&self, url: &str, sign: Option<Instant>) {
        if let Some(one) = self.carried.lock().unwrap_or_else(|e| e.into_inner()).get_mut(url) {
            one.last_sign = sign;
        }
    }

    fn note_answer(&self, provider: &'static str) {
        self.hosts.lock().unwrap_or_else(|e| e.into_inner()).remove(provider);
    }

    /// How long the picture at `url` is still left alone because its host did not answer.
    fn rest_of(&self, url: &str) -> Option<Duration> {
        let failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        failed.get(url).and_then(|until| until.checked_duration_since(Instant::now()))
    }

    fn note_failure(&self, provider: &'static str, url: &str) {
        let now = Instant::now();
        let until = now + SILENCE;
        let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        failed.retain(|_, until| *until > now);
        failed.insert(url.to_string(), until);
        drop(failed);
        let mut hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let host = hosts.entry(provider).or_default();
        host.failures += 1;
        if host.failures >= FAILURES_IN_A_ROW {
            host.slow_until = Some(until);
        }
    }

    fn note_slowness(&self, provider: &'static str) {
        let mut hosts = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        hosts.entry(provider).or_default().slow_until = Some(Instant::now() + SILENCE);
    }
}

/// A picture ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
    /// The stored picture is past its time and its host could not be asked.
    pub stale: bool,
}

fn content_type(extension: &str) -> &'static str {
    match extension {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

/// A copy of a picture that is smaller than the picture.
struct Smaller {
    height: u32,
    bytes: Vec<u8>,
    /// Of the format it was written in.
    extension: &'static str,
}

/// The width and height of a picture.
fn dimensions(picture: &[u8]) -> image::ImageResult<(u32, u32)> {
    image::ImageReader::new(Cursor::new(picture)).with_guessed_format()?.into_dimensions()
}

/// Copies of a picture at `heights`, the largest first, each made from the one before it.
async fn smaller(picture: Bytes, heights: Vec<u32>) -> std::result::Result<Vec<Smaller>, String> {
    static ROOM: Semaphore = Semaphore::const_new(RESIZED_AT_ONCE);
    let (_, height) = dimensions(&picture).map_err(|error| error.to_string())?;
    // What is made from the copy that is kept needs little memory, and a page waits for it.
    let room = if height > KEPT { ROOM.acquire().await.ok() } else { None };
    let work = move || {
        // Given back here: the work goes on when nobody waits for it any longer.
        let _room = room;
        let mut picture = image::load_from_memory(&picture).map_err(|error| error.to_string())?;
        let mut copies = Vec::new();
        for height in heights {
            let width =
                (u64::from(picture.width()) * u64::from(height) / u64::from(picture.height().max(1))).max(1);
            picture = picture.resize_exact(width as u32, height, image::imageops::FilterType::Lanczos3);
            let (bytes, extension) = written(&picture)?;
            copies.push(Smaller { height, bytes, extension });
        }
        Ok(copies)
    };
    tokio::task::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

/// A picture as a file, with the extension of the format it was written in.
fn written(small: &image::DynamicImage) -> std::result::Result<(Vec<u8>, &'static str), String> {
    let mut out = Vec::new();
    if small.color().has_alpha() {
        small.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|error| error.to_string())?;
        Ok((out, "png"))
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
        small.to_rgb8().write_with_encoder(encoder).map_err(|error| error.to_string())?;
        Ok((out, "jpg"))
    }
}

/// The stored file of a picture.
struct Stored {
    file: PathBuf,
    extension: &'static str,
    /// It is the size that was asked for, and not what that size is made from.
    exact: bool,
}

/// The height a picture is made smaller to when `height` is asked for: none when the picture is
/// no higher than that.
fn below(row: &image_row::Model, height: Option<u32>) -> Option<u32> {
    height.filter(|height| i64::from(*height) < i64::from(row.height))
}

fn not_yet(runtime: &Runtime, retry_after: Duration) -> Error {
    Error::NotYet { provider: runtime.provider.info().name.to_string(), retry_after }
}

fn later(from: DateTime<Utc>, by: Duration) -> DateTime<Utc> {
    from + chrono::Duration::from_std(by).unwrap_or(chrono::Duration::MAX)
}

impl Gateway {
    fn image_folder(&self, row: &image_row::Model) -> PathBuf {
        self.fs.app_data().join("metadata").join("images").join(format!("{:02x}", row.id.rem_euclid(256)))
    }

    fn original_file(&self, row: &image_row::Model) -> PathBuf {
        self.image_folder(row).join(format!("{}.{}", row.id, row.extension))
    }

    fn copy_file(&self, row: &image_row::Model, height: u32, extension: &str) -> PathBuf {
        self.image_folder(row).join(format!("{}-{height}.{extension}", row.id))
    }

    /// The copy of a picture at one height, when it is stored.
    async fn stored_copy(&self, row: &image_row::Model, height: u32) -> Option<Stored> {
        for extension in COPIES {
            let file = self.copy_file(row, height, extension);
            if self.fs.exists(&file).await {
                return Some(Stored { file, extension, exact: true });
            }
        }
        None
    }

    /// The stored file a picture is served from or made from: at `height`, or at its own size
    /// when that is none.
    async fn stored(&self, row: &image_row::Model, height: Option<u32>) -> Option<Stored> {
        if let Some(height) = height
            && let Some(copy) = self.stored_copy(row, height).await
        {
            return Some(copy);
        }
        let file = self.original_file(row);
        if self.fs.exists(&file).await {
            let extension = COPIES.into_iter().find(|known| *known == row.extension).unwrap_or("webp");
            return Some(Stored { file, extension, exact: height.is_none() });
        }
        height?;
        self.stored_copy(row, KEPT).await.map(|copy| Stored { exact: false, ..copy })
    }

    /// The provider whose pictures are served from the host of `url`.
    fn image_host(&self, url: &Url) -> Result<&Arc<Runtime>> {
        let host = url.host_str().unwrap_or_default();
        let serves = |runtime: &&Arc<Runtime>| {
            runtime.provider.info().hosts.iter().any(|known| known.images && known.covers(host))
        };
        self.runtimes.iter().find(serves).filter(|_| url.scheme() == "https").ok_or_else(|| {
            Error::invalid(
                "pictures are fetched over https from the picture hosts of the metadata providers only",
            )
        })
    }

    /// The address of a picture, and the provider it is fetched from. Refuses other addresses
    /// and heights than pictures can be had at.
    fn picture_at(&self, url: &str, height: Option<u32>) -> Result<(&Arc<Runtime>, Url)> {
        if let Some(height) = height
            && !HEIGHTS.contains(&height)
        {
            return Err(Error::invalid(
                "a picture can be had at its own size or at a height of 35, 70, 180, 250, 360 or 500 pixels",
            ));
        }
        let parsed =
            Url::parse(url).map_err(|_| Error::invalid("the address of the picture is not an address"))?;
        Ok((self.image_host(&parsed)?, parsed))
    }

    /// The picture at `url`, at its own size or at one of [`HEIGHTS`], for work that can wait
    /// until its host has sent it.
    pub async fn image(&self, url: &str, height: Option<u32>) -> Result<Picture> {
        let (runtime, parsed) = self.picture_at(url, height)?;
        let key = parsed.to_string();
        let mut known = self.image_row(&key).await?;
        // What was fetched for somebody else may not hold what this size is made from, and it can
        // be cleared away before it is read: then it is fetched once more.
        for fetches in 0..=3 {
            if let Some(row) = known.as_ref().filter(|row| row.expires_at > mediarr_db::now())
                && let Some(picture) = self.stored_picture(row, height, false).await?
            {
                return Ok(picture);
            }
            if fetches == 3 {
                break;
            }
            match self.fetched(runtime, &parsed, &key, known.as_ref(), height).await {
                Ok(row) => known = Some(row),
                Err(error) => {
                    let unanswered = matches!(
                        error,
                        Error::RateLimited { .. } | Error::Unreachable { .. } | Error::Unexpected { .. }
                    );
                    let Some(row) = known.filter(|_| unanswered) else { return Err(error) };
                    return self.stored_picture(&row, height, true).await?.ok_or(error);
                }
            }
        }
        Err(Error::Internal("the picture was stored and is not there".into()))
    }

    /// The picture at `url` for a page: the stored one, also when it is past its time, or what
    /// its host sends within a moment. After that the error says when to ask again, and the
    /// picture is fetched on meanwhile.
    pub async fn image_soon(self: &Arc<Self>, url: &str, height: Option<u32>) -> Result<Picture> {
        let (runtime, parsed) = self.picture_at(url, height)?;
        let key = parsed.to_string();
        let asked = tokio::time::Instant::now();
        // What came for somebody who asked at the same time may not hold what this size is made
        // from.
        for _ in 0..3 {
            if let Some(row) = self.image_row(&key).await? {
                let stale = row.expires_at <= mediarr_db::now();
                if let Some(picture) = self.stored_picture(&row, height, stale).await? {
                    if stale && let Err(error) = self.carry(runtime, &key, height) {
                        tracing::debug!(url = key, %error, "a stored picture is not asked for again now");
                    }
                    return Ok(picture);
                }
            }
            if self.fetching.is_absent(&key) {
                return Err(Error::not_found(format!("the picture at {}", runtime.provider.info().name)));
            }
            let mut outcome = self.carry(runtime, &key, height)?;
            let slow = self.fetching.host(runtime.id()).is_slow();
            let until = if slow { tokio::time::Instant::now() } else { asked + PAGE_PATIENCE };
            match tokio::time::timeout_at(until, outcome.wait_for(Option::is_some)).await {
                Ok(Ok(outcome)) => outcome.clone().unwrap_or(Ok(()))?,
                Ok(Err(_)) => return Err(Error::Internal("the picture was given up".into())),
                Err(_) => {
                    if !slow {
                        self.fetching.note_slowness(runtime.id());
                    }
                    return Err(not_yet(runtime, ON_ITS_WAY));
                }
            }
        }
        Err(not_yet(runtime, ON_ITS_WAY))
    }

    /// Has a task fetch the picture at the address `key`, unless one is at it already. The task
    /// goes on when nobody waits for it any longer. Refuses for a while after the picture failed,
    /// and when enough pictures are on their way from hosts that are slow.
    fn carry(self: &Arc<Self>, runtime: &Runtime, key: &str, height: Option<u32>) -> Result<Outcome> {
        let host = self.fetching.host(runtime.id());
        let mut carried = self.fetching.carried.lock().unwrap_or_else(|e| e.into_inner());
        // The task of a closed channel has ended.
        carried.retain(|_, one| one.outcome.has_changed().is_ok());
        if let Some(one) = carried.get(key) {
            return Ok(one.outcome.clone());
        }
        if let Some(rest) = self.fetching.rest_of(key) {
            return Err(not_yet(runtime, rest));
        }
        let from_here = || carried.values().filter(|one| one.provider == runtime.id());
        let coming = from_here().filter(|one| !one.is_silent()).count();
        if host.is_slow() && (coming >= MOST_AT_ONCE || from_here().count() >= MOST_ON_THEIR_WAY) {
            return Err(not_yet(runtime, ON_ITS_WAY));
        }
        let (done, outcome) = watch::channel(None);
        let one = Carried { provider: runtime.id(), outcome: outcome.clone(), last_sign: None };
        carried.insert(key.to_string(), one);
        let (gateway, url) = (self.clone(), key.to_string());
        tokio::spawn(async move {
            let came = gateway.image(&url, height).await.map(drop);
            if let Err(error) = &came {
                tracing::debug!(url, %error, "a picture for a page did not come");
            }
            done.send_replace(Some(came));
        });
        Ok(outcome)
    }

    async fn image_row(&self, key: &str) -> Result<Option<image_row::Model>> {
        Ok(image_row::Entity::find()
            .filter(image_row::Column::Url.eq(key))
            .one(self.shared.db.conn())
            .await?)
    }

    /// A stored picture at `height`, or at its own size when that is none. The copy of that
    /// height is made when there is none yet. None when nothing is stored to make it from.
    async fn stored_picture(
        &self,
        row: &image_row::Model,
        height: Option<u32>,
        stale: bool,
    ) -> Result<Option<Picture>> {
        let _turn = self.fetching.turn(&row.url).await;
        let wanted = below(row, height);
        let Some(stored) = self.stored(row, wanted).await else { return Ok(None) };
        let bytes = self.fs.read(&stored.file).await?;
        let now = mediarr_db::now();
        if now - row.last_used_at > chrono::Duration::hours(1) {
            image_row::Entity::update_many()
                .col_expr(image_row::Column::LastUsedAt, Expr::value(now))
                .filter(image_row::Column::Id.eq(row.id))
                .exec(self.shared.db.conn())
                .await?;
        }
        let Some(height) = wanted.filter(|_| !stored.exact) else {
            return Ok(Some(Picture { content_type: content_type(stored.extension), bytes, stale }));
        };
        let copy = smaller(bytes.into(), vec![height])
            .await
            .and_then(|copies| copies.into_iter().next().ok_or_else(|| "nothing was made".to_string()))
            .map_err(|error| Error::Internal(format!("the picture could not be resized: {error}")))?;
        self.fs.write_atomic(&self.copy_file(row, height, copy.extension), &copy.bytes).await?;
        image_row::Entity::update_many()
            .col_expr(
                image_row::Column::VariantSize,
                mediarr_db::sea_orm::sea_query::ExprTrait::add(
                    Expr::col(image_row::Column::VariantSize),
                    copy.bytes.len() as i64,
                ),
            )
            .filter(image_row::Column::Id.eq(row.id))
            .exec(self.shared.db.conn())
            .await?;
        Ok(Some(Picture { content_type: content_type(copy.extension), bytes: copy.bytes, stale }))
    }

    /// The picture as fetched now, by this caller or by one who was already at it.
    async fn fetched(
        &self,
        runtime: &Arc<Runtime>,
        url: &Url,
        key: &str,
        known: Option<&image_row::Model>,
        height: Option<u32>,
    ) -> Result<image_row::Model> {
        if self.fetching.is_absent(key) {
            return Err(Error::not_found(format!("the picture at {}", runtime.provider.info().name)));
        }
        let question = self.fetch_image(runtime, url, key, known, height);
        self.fetching.asked.ask(key.to_string(), question).await
    }

    /// Fetches a picture from its host and stores it in the form that `height` needs, or
    /// confirms the stored one.
    async fn fetch_image(
        &self,
        runtime: &Arc<Runtime>,
        url: &Url,
        key: &str,
        known: Option<&image_row::Model>,
        height: Option<u32>,
    ) -> Result<image_row::Model> {
        let name = runtime.provider.info().name.to_string();
        let unexpected =
            |detail: String| Error::Unexpected { provider: name.clone(), detail: runtime.redact(&detail) };
        let patience =
            Duration::from_secs(self.shared.settings.get::<MetadataSettings>().longest_wait_seconds);
        runtime
            .pictures
            .acquire(patience)
            .await
            .map_err(|retry_after| Error::RateLimited { provider: name.clone(), retry_after })?;
        let (agent, _) = self.shared.user_agent(runtime);
        let mut headers = vec![("accept", "image/*".to_string()), ("user-agent", agent)];
        // The stored file can only be confirmed while it is still there, and enough.
        if let Some(row) = known
            && self.stored(row, below(row, height)).await.is_some()
        {
            headers.extend(row.etag.clone().map(|etag| ("if-none-match", etag)));
            headers.extend(row.last_modified.clone().map(|modified| ("if-modified-since", modified)));
        }
        let mut request = Request::get(url.as_str())
            .map_err(|error| unexpected(error.to_string()))?
            .timeout(mediarr_http::api_request_timeout(TIMEOUT));
        for (header, value) in &headers {
            request = request.header(header, value).map_err(|error| unexpected(error.to_string()))?;
        }
        self.fetching.note_sign(key, Some(Instant::now()));
        let mut response = self.shared.http.execute(request).await.map_err(|error| {
            // A refusal of our own says nothing about the host.
            if !error.is_refused() {
                self.fetching.note_failure(runtime.id(), key);
            }
            Error::Unreachable { provider: name.clone(), detail: runtime.redact(&error.to_string()) }
        })?;
        self.fetching.note_sign(key, Some(Instant::now()));
        self.fetching.note_answer(runtime.id());
        let status = response.status();
        let header = |name: &str| {
            response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
        };
        let now = mediarr_db::now();
        if status == StatusCode::NOT_MODIFIED
            && let Some(row) = known
        {
            image_row::Entity::update_many()
                .col_expr(image_row::Column::ExpiresAt, Expr::value(later(now, LIFETIME)))
                .filter(image_row::Column::Id.eq(row.id))
                .exec(self.shared.db.conn())
                .await?;
            return Ok(image_row::Model { expires_at: later(now, LIFETIME), ..row.clone() });
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            self.fetching.note_absent(key);
            return Err(Error::not_found(format!("the picture at {name}")));
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
            let asked = header("retry-after").and_then(|value| retry_after(&value));
            let retry_after = asked.unwrap_or(Duration::from_secs(5)).min(LONGEST_REST);
            runtime.pictures.hold(retry_after);
            return Err(Error::RateLimited { provider: name, retry_after });
        }
        if !status.is_success() {
            return Err(unexpected(format!("its picture host answered {status}")));
        }
        let (etag, last_modified) = (header("etag"), header("last-modified"));
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() > LARGEST => {
                    return Err(unexpected("the picture is larger than any picture should be".into()));
                }
                Ok(Some(chunk)) => {
                    self.fetching.note_sign(key, Some(Instant::now()));
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    return Err(Error::Unreachable {
                        provider: name,
                        detail: runtime.redact(&error.to_string()),
                    });
                }
            }
        }
        self.fetching.note_sign(key, None);
        let extension = match image::guess_format(&bytes) {
            Ok(ImageFormat::Jpeg) => "jpg",
            Ok(ImageFormat::Png) => "png",
            Ok(ImageFormat::WebP) => "webp",
            _ => {
                return Err(unexpected(
                    "what its picture host sent is not a JPEG, PNG or WebP picture".into(),
                ));
            }
        };
        let asked = height;
        let (width, height) =
            dimensions(&bytes).map_err(|error| unexpected(format!("the picture cannot be read: {error}")))?;
        let bytes = Bytes::from(bytes);
        let mut copies = Vec::new();
        if let Some(asked) = asked.filter(|_| height > KEPT) {
            let mut heights = vec![KEPT];
            heights.extend((asked < KEPT).then_some(asked));
            match smaller(bytes.clone(), heights).await {
                Ok(made) => copies = made,
                Err(error) => {
                    tracing::debug!(url = key, %error, "a picture that cannot be made smaller is stored as it is");
                }
            }
        }
        let original = copies.is_empty().then_some(bytes);
        let _turn = self.fetching.turn(key).await;
        if let Some(row) = self.image_row(key).await? {
            self.remove_image_files(&row).await;
        }
        let row = image_row::ActiveModel {
            url: Set(key.to_string()),
            provider: Set(runtime.id().to_string()),
            content_type: Set(content_type(extension).to_string()),
            extension: Set(extension.to_string()),
            width: Set(i32::try_from(width).unwrap_or(i32::MAX)),
            height: Set(i32::try_from(height).unwrap_or(i32::MAX)),
            size: Set(original.as_ref().map_or(0, |bytes| bytes.len() as i64)),
            variant_size: Set(copies.iter().map(|copy| copy.bytes.len() as i64).sum()),
            etag: Set(etag),
            last_modified: Set(last_modified),
            fetched_at: Set(now),
            expires_at: Set(later(now, LIFETIME)),
            last_used_at: Set(now),
            ..Default::default()
        };
        image_row::Entity::insert(row)
            .on_conflict(
                OnConflict::column(image_row::Column::Url)
                    .update_columns([
                        image_row::Column::Provider,
                        image_row::Column::ContentType,
                        image_row::Column::Extension,
                        image_row::Column::Width,
                        image_row::Column::Height,
                        image_row::Column::Size,
                        image_row::Column::VariantSize,
                        image_row::Column::Etag,
                        image_row::Column::LastModified,
                        image_row::Column::FetchedAt,
                        image_row::Column::ExpiresAt,
                        image_row::Column::LastUsedAt,
                    ])
                    .to_owned(),
            )
            .exec(self.shared.db.conn())
            .await?;
        let row = self
            .image_row(key)
            .await?
            .ok_or_else(|| Error::Internal("the picture was stored and is not there".into()))?;
        self.fs.create_dir_all(&self.image_folder(&row)).await?;
        if let Some(bytes) = original {
            self.fs.write_atomic(&self.original_file(&row), &bytes).await?;
        }
        for copy in copies {
            self.fs.write_atomic(&self.copy_file(&row, copy.height, copy.extension), &copy.bytes).await?;
        }
        Ok(row)
    }

    /// Removes the stored original of a picture and every copy made of it.
    async fn remove_image_files(&self, row: &image_row::Model) {
        let mut files = vec![self.original_file(row)];
        for extension in ["jpg", "png", "webp"].into_iter().filter(|extension| *extension != row.extension) {
            files.push(self.image_folder(row).join(format!("{}.{extension}", row.id)));
        }
        for height in HEIGHTS {
            files.extend(COPIES.into_iter().map(|extension| self.copy_file(row, height, extension)));
        }
        for file in files {
            if self.fs.exists(&file).await
                && let Err(error) = self.fs.remove_file(&file).await
            {
                tracing::warn!(file = %file.display(), %error, "a stored picture could not be removed");
            }
        }
    }

    async fn remove_images(&self, rows: Vec<image_row::Model>) -> Result<u64> {
        let mut removed = 0;
        for row in rows {
            let _turn = self.fetching.turn(&row.url).await;
            removed += self.remove_image(&row).await?;
        }
        Ok(removed)
    }

    /// Removes a picture with its files. The caller has its turn.
    async fn remove_image(&self, row: &image_row::Model) -> Result<u64> {
        self.remove_image_files(row).await;
        Ok(image_row::Entity::delete_by_id(row.id).exec(self.shared.db.conn()).await?.rows_affected)
    }

    /// Whether the stored file of a picture is there, at the size it was stored at. A picture
    /// without its original has the copy made in its place.
    async fn is_whole(&self, row: &image_row::Model) -> bool {
        match self.fs.metadata(&self.original_file(row)).await {
            Ok(meta) => i64::try_from(meta.len()).is_ok_and(|len| len == row.size),
            Err(_) => row.size == 0 && self.stored_copy(row, KEPT).await.is_some(),
        }
    }

    /// How many pictures are kept and how many bytes they take, copies included.
    pub(crate) async fn image_totals(&self) -> Result<(i64, i64)> {
        let count = image_row::Entity::find().count(self.shared.db.conn()).await?;
        let sums: Option<(Option<i64>, Option<i64>)> = image_row::Entity::find()
            .select_only()
            .column_as(
                Expr::from(Func::cast_as(Func::sum(Expr::col(image_row::Column::Size)), "bigint")),
                "size",
            )
            .column_as(
                Expr::from(Func::cast_as(Func::sum(Expr::col(image_row::Column::VariantSize)), "bigint")),
                "variant_size",
            )
            .into_tuple()
            .one(self.shared.db.conn())
            .await?;
        let (size, copies) = sums.unwrap_or_default();
        Ok((i64::try_from(count).unwrap_or(i64::MAX), size.unwrap_or(0) + copies.unwrap_or(0)))
    }

    /// Removes the pictures whose stored file is gone or is not the size it was stored at:
    /// cut short or overwritten (upstream's `DeleteBadMediaCovers`). They are fetched again
    /// when next asked for.
    pub(crate) async fn remove_bad_images(&self) -> Result<u64> {
        let mut removed = 0;
        let mut after = 0i64;
        loop {
            let rows = image_row::Entity::find()
                .filter(image_row::Column::Id.gt(after))
                .order_by_asc(image_row::Column::Id)
                .limit(500)
                .all(self.shared.db.conn())
                .await?;
            let Some(last) = rows.last() else { return Ok(removed) };
            after = last.id;
            for row in rows {
                if self.is_whole(&row).await {
                    continue;
                }
                // It may be on its way in, or stored anew since the row was read.
                let _turn = self.fetching.turn(&row.url).await;
                if let Some(row) = self.image_row(&row.url).await?
                    && !self.is_whole(&row).await
                {
                    removed += self.remove_image(&row).await?;
                }
            }
        }
    }

    /// Removes every stored picture, or those of one provider.
    pub(crate) async fn purge_images(&self, provider: Option<&str>) -> Result<u64> {
        self.fetching.forget_absences();
        let mut removed = 0;
        loop {
            let mut query = image_row::Entity::find();
            if let Some(provider) = provider {
                query = query.filter(image_row::Column::Provider.eq(provider));
            }
            let rows =
                query.order_by_asc(image_row::Column::Id).limit(200).all(self.shared.db.conn()).await?;
            if rows.is_empty() {
                return Ok(removed);
            }
            removed += self.remove_images(rows).await?;
        }
    }

    /// Removes the original of a picture that is higher than [`KEPT`] and leaves its copies,
    /// after making the one all others are made from. Says how many bytes that freed.
    async fn drop_original(&self, url: &str) -> Result<i64> {
        let _turn = self.fetching.turn(url).await;
        let Some(row) = &self.image_row(url).await? else { return Ok(0) };
        let mut added = 0;
        if self.stored_copy(row, KEPT).await.is_none() {
            let bytes = self.fs.read(&self.original_file(row)).await?;
            let made = smaller(bytes.into(), vec![KEPT]).await.map_err(Error::Internal)?;
            added = made.iter().map(|copy| copy.bytes.len() as i64).sum();
            // Nothing is gained with an original that is as small as its copy.
            if added >= row.size {
                return Ok(0);
            }
            for copy in made {
                self.fs.write_atomic(&self.copy_file(row, KEPT, copy.extension), &copy.bytes).await?;
            }
        }
        self.fs.remove_file(&self.original_file(row)).await?;
        image_row::Entity::update_many()
            .col_expr(image_row::Column::Size, Expr::value(0i64))
            .col_expr(image_row::Column::VariantSize, Expr::value(row.variant_size + added))
            .filter(image_row::Column::Id.eq(row.id))
            .exec(self.shared.db.conn())
            .await?;
        Ok(row.size - added)
    }

    /// Removes originals of pictures that are shown as copies, the least recently used first,
    /// until at most `max_bytes` are kept.
    async fn drop_originals(&self, max_bytes: u64) -> Result<()> {
        let mut total = self.image_totals().await?.1;
        let most = i64::try_from(max_bytes).unwrap_or(i64::MAX);
        if total <= most {
            return Ok(());
        }
        let candidates: Vec<String> = image_row::Entity::find()
            .select_only()
            .column(image_row::Column::Url)
            .filter(image_row::Column::Size.gt(0))
            .filter(image_row::Column::VariantSize.gt(0))
            .filter(image_row::Column::Height.gt(KEPT))
            .order_by_asc(image_row::Column::LastUsedAt)
            .order_by_asc(image_row::Column::Id)
            .into_tuple()
            .all(self.shared.db.conn())
            .await?;
        for url in candidates {
            if total <= most {
                break;
            }
            match self.drop_original(&url).await {
                Ok(freed) => total -= freed,
                Err(error) => tracing::debug!(url, %error, "the original of a picture stays"),
            }
        }
        Ok(())
    }

    /// The most megabytes of pictures the user allows, when the pictures in use did not fit
    /// into that at the last housekeeping.
    pub fn pictures_out_of_room(&self) -> Option<u32> {
        let allowed = self.shared.settings.get::<MetadataSettings>().cache.image_max_megabytes;
        let short = *self.out_of_room.lock().unwrap_or_else(|e| e.into_inner());
        short.filter(|short| allowed <= *short).map(|_| allowed)
    }

    /// Removes pictures nobody asked for in `keep`. When what is left is more than `max_bytes`,
    /// the originals of pictures shown as copies go, then the least recently used pictures.
    pub(crate) async fn prune_images(&self, keep: Duration, max_bytes: u64) -> Result<u64> {
        let cutoff = mediarr_db::now() - chrono::Duration::from_std(keep).unwrap_or(chrono::Duration::MAX);
        let mut removed = 0;
        loop {
            let rows = image_row::Entity::find()
                .filter(image_row::Column::LastUsedAt.lte(cutoff))
                .limit(200)
                .all(self.shared.db.conn())
                .await?;
            if rows.is_empty() {
                break;
            }
            removed += self.remove_images(rows).await?;
        }
        self.drop_originals(max_bytes).await?;
        let used_since = mediarr_db::now() - IN_USE;
        let mut in_use = false;
        loop {
            let total = u64::try_from(self.image_totals().await?.1).unwrap_or(0);
            if total <= max_bytes {
                break;
            }
            let rows = image_row::Entity::find()
                .order_by_asc(image_row::Column::LastUsedAt)
                .order_by_asc(image_row::Column::Id)
                .limit(50)
                .all(self.shared.db.conn())
                .await?;
            if rows.is_empty() {
                break;
            }
            let mut over = total - max_bytes;
            let mut going = Vec::new();
            for row in rows {
                if over == 0 {
                    break;
                }
                over = over.saturating_sub(u64::try_from(row.size + row.variant_size).unwrap_or(0).max(1));
                in_use |= row.last_used_at > used_since;
                going.push(row);
            }
            removed += self.remove_images(going).await?;
        }
        let allowed = self.shared.settings.get::<MetadataSettings>().cache.image_max_megabytes;
        *self.out_of_room.lock().unwrap_or_else(|e| e.into_inner()) = in_use.then_some(allowed);
        Ok(removed)
    }
}
