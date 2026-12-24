//! Finding what subtitles media files have and miss, searching the providers, and writing,
//! changing and removing subtitle files.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Utc};
use futures_util::FutureExt;
use mediarr_core::commands::CommandContext;
use mediarr_core::events::Action;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, NotSet, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use mediarr_fs::Mutation;
use mediarr_import::local::is_media;
use mediarr_releases::ReleaseKind;
use serde_json::{Value, json};

use crate::embedded::{self, Probe};
use crate::entity::{file, history, probe, title_profile, wanted};
use crate::error::{Error, ProviderError, Result};
use crate::format::{SubDoc, SubFormat, encoding};
use crate::language::{Language, SubLang, is_named_for, parse_file_name};
use crate::media::{MediaKind, SubtitleMedia};
use crate::model::*;
use crate::mods::{self, Mod};
use crate::output::{self, PostVars, WebhookAction};
use crate::pool::FORCED_OFF;
use crate::profiles::{self, Entry, HiMode, Requirements, SubtitleProfile};
use crate::providers::{self, Cx, Found, Provider};
use crate::score::{self, Matches, Scored};
use crate::service::{HISTORY_RESOURCE, SUBTITLE_RESOURCE, Subtitles, WANTED_RESOURCE, language_name};
use crate::settings::SubtitleSettings;
use crate::video::Video;

/// What happened, as the history records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryAction {
    Downloaded,
    Manual,
    Upgraded,
    Uploaded,
    Deleted,
    Synced,
    Translated,
    Extracted,
    Modified,
    Blacklisted,
}

impl HistoryAction {
    pub fn as_str(self) -> &'static str {
        match self {
            HistoryAction::Downloaded => "downloaded",
            HistoryAction::Manual => "manual",
            HistoryAction::Upgraded => "upgraded",
            HistoryAction::Uploaded => "uploaded",
            HistoryAction::Deleted => "deleted",
            HistoryAction::Synced => "synced",
            HistoryAction::Translated => "translated",
            HistoryAction::Extracted => "extracted",
            HistoryAction::Modified => "modified",
            HistoryAction::Blacklisted => "blacklisted",
        }
    }

    fn webhook(self) -> WebhookAction {
        match self {
            HistoryAction::Downloaded | HistoryAction::Extracted => WebhookAction::Downloaded,
            HistoryAction::Manual => WebhookAction::Manual,
            HistoryAction::Upgraded => WebhookAction::Upgraded,
            HistoryAction::Uploaded => WebhookAction::Uploaded,
            HistoryAction::Deleted | HistoryAction::Blacklisted => WebhookAction::Deleted,
            HistoryAction::Synced => WebhookAction::Synced,
            HistoryAction::Translated => WebhookAction::Translated,
            HistoryAction::Modified => WebhookAction::Modified,
        }
    }
}

/// The actions that change the text of a subtitle, but not whose it is.
const SAME_SUBTITLE: [&str; 2] = ["synced", "modified"];

/// How far a search for a media file's subtitles got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reached {
    /// The file is missing nothing.
    NothingMissing,
    /// A provider was asked.
    Asked,
    /// No enabled provider has subtitles of these languages for this kind of video.
    Nobody,
    /// Every provider that could be asked is paused after errors.
    AllPaused,
}

/// A media file that lacks subtitles, as the wanted search goes through them.
#[derive(Debug)]
struct WantedFile {
    id: i64,
    kind: Option<MediaKind>,
    missing: Vec<SubLang>,
    /// Whether it is time to search for one of them again.
    due: bool,
}

/// What the providers answered.
#[derive(Debug)]
pub(crate) struct Answers {
    pub found: Vec<Found>,
    /// The providers that failed, with why.
    pub failures: Vec<String>,
    /// The providers left out as paused, with until when.
    pub paused: Vec<String>,
    pub reached: Reached,
}

/// A record for the history.
#[derive(Debug, Clone, Default)]
pub(crate) struct Record {
    pub language: Option<String>,
    pub provider: Option<String>,
    pub subtitle_id: Option<String>,
    pub score: Option<i32>,
    pub score_out_of: Option<i32>,
    pub description: String,
    pub subtitles_path: Option<String>,
    pub matched: Vec<String>,
    pub not_matched: Vec<String>,
    pub upgraded_from: Option<i64>,
}

/// Where a subtitle being written came from.
#[derive(Debug, Clone)]
pub(crate) struct Origin {
    pub action: HistoryAction,
    pub found: Option<Found>,
    pub score: Option<i32>,
    pub matched: Vec<String>,
    pub not_matched: Vec<String>,
    /// The history record of the subtitle it takes the place of, for an upgrade.
    pub replaces: Option<history::Model>,
    /// Whether nobody asked for just this subtitle. It then takes no other subtitle's place, but
    /// for one Mediarr downloaded.
    pub automatic: bool,
}

/// A subtitle that was written.
#[derive(Debug, Clone)]
pub struct Saved {
    pub path: PathBuf,
    pub message: String,
}

/// The rows of [`file`] with when each file was last changed as Mediarr knows it.
pub(crate) mod written {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;
    use mediarr_db::sea_orm_migration::prelude::*;
    use mediarr_db::sea_orm_migration::schema::big_integer_null;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_file")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_file_id: i64,
        pub language: String,
        pub forced: bool,
        pub hi: bool,
        #[sea_orm(column_type = "Text", nullable)]
        pub path: Option<String>,
        pub size: i64,
        pub provider: Option<String>,
        pub score: Option<i32>,
        /// Milliseconds since the epoch; none when nobody has looked yet.
        pub modified: Option<i64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}

    #[derive(Debug)]
    pub struct Modified;

    impl MigrationName for Modified {
        fn name(&self) -> &str {
            "subtitles_0002_file_modified"
        }
    }

    #[async_trait::async_trait]
    impl MigrationTrait for Modified {
        async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
            m.alter_table(
                Table::alter().table("subtitle_file").add_column(big_integer_null("modified")).to_owned(),
            )
            .await
        }
    }
}

/// How far the time of a file may be from the one noted. Some disks keep it in steps of two
/// seconds, which shows only once the file is read from the disk again.
const SAME_TIME_MS: i64 = 2000;

/// What tells whether a subtitle file is still as Mediarr left it: its size, and when it was
/// changed, in milliseconds since the epoch. The size alone does not: a subtitle whose times
/// were moved has the same.
#[derive(Debug, Clone, Copy, Default)]
struct Stamp {
    size: i64,
    modified: i64,
}

impl Stamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        let modified = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok());
        Self { size: meta.len() as i64, modified: modified.map(|d| d.as_millis() as i64).unwrap_or(0) }
    }

    /// Whether the file is the one a row was written for.
    fn is_of(&self, row: &written::Model) -> bool {
        self.size == row.size && row.modified.is_none_or(|m| (m - self.modified).abs() <= SAME_TIME_MS)
    }
}

/// The stopwords the language of a subtitle without a language in its name is told by.
const STOPWORDS: &[(&str, &[&str])] = &[
    ("en", &["the", "and", "you", "that", "is", "what", "this", "to", "it", "of", "have", "don't", "i'm"]),
    ("fr", &["le", "la", "les", "et", "est", "je", "vous", "pas", "que", "une", "c'est", "qui", "il"]),
    ("es", &["el", "la", "que", "de", "y", "es", "no", "lo", "los", "por", "qué", "una", "está"]),
    ("de", &["der", "die", "und", "ist", "das", "nicht", "ich", "sie", "du", "ein", "zu", "mit", "wir"]),
    ("it", &["il", "che", "non", "è", "di", "la", "un", "per", "sono", "mi", "ho", "questo", "ci"]),
    ("pt", &["que", "não", "o", "de", "é", "um", "uma", "você", "eu", "para", "com", "está", "isso"]),
    ("nl", &["de", "het", "een", "en", "is", "niet", "ik", "je", "dat", "wat", "van", "zijn", "we"]),
    ("sv", &["och", "det", "att", "jag", "är", "inte", "du", "en", "som", "på", "vi", "har", "med"]),
    ("da", &["og", "det", "er", "jeg", "ikke", "du", "en", "at", "har", "på", "vi", "med", "der"]),
    ("no", &["og", "det", "er", "jeg", "ikke", "du", "en", "å", "har", "på", "vi", "med", "som"]),
    ("pl", &["nie", "się", "to", "jest", "że", "na", "co", "jak", "ja", "mnie", "tak", "czy", "ale"]),
    ("ro", &["și", "nu", "că", "este", "pe", "în", "ce", "să", "mai", "un", "o", "am", "eu"]),
    ("hu", &["a", "az", "és", "nem", "hogy", "egy", "van", "meg", "de", "csak", "én", "ez", "mi"]),
    ("cs", &["je", "to", "se", "na", "že", "jsem", "ne", "co", "tak", "ale", "jak", "mi", "si"]),
    ("tr", &["bir", "ve", "bu", "ne", "için", "değil", "ben", "sen", "mi", "çok", "var", "o", "da"]),
    ("fi", &["ja", "on", "ei", "se", "että", "mitä", "minä", "sinä", "olen", "hän", "me", "oli", "tämä"]),
    ("hr", &["je", "da", "ne", "se", "to", "i", "u", "sam", "što", "na", "ti", "li", "mi"]),
    (
        "id",
        &["yang", "dan", "itu", "ini", "tidak", "aku", "kau", "ada", "apa", "kita", "akan", "dengan", "di"],
    ),
];

/// The language of a subtitle's text, from its script or its commonest words.
pub fn detect_language(text: &str) -> Option<Language> {
    let mut scripts: HashMap<&str, usize> = HashMap::new();
    for c in text.chars().take(20_000) {
        let script = match c as u32 {
            0x0400..=0x04FF => "ru",
            0x0370..=0x03FF => "el",
            0x0590..=0x05FF => "he",
            0x0600..=0x06FF => "ar",
            0x0900..=0x097F => "hi",
            0x0E00..=0x0E7F => "th",
            0x3040..=0x30FF => "ja",
            0xAC00..=0xD7AF => "ko",
            0x4E00..=0x9FFF => "zh",
            _ => continue,
        };
        *scripts.entry(script).or_default() += 1;
    }
    if let Some((code, count)) = scripts.iter().max_by_key(|(_, n)| **n)
        && *count > 50
    {
        let code = match *code {
            "zh" if scripts.get("ja").copied().unwrap_or(0) > 20 => "ja",
            "ru" => cyrillic_language(text),
            "ar" => arabic_language(text),
            other => other,
        };
        return Language::from_code2(code);
    }
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .take(5000)
        .map(str::to_lowercase)
        .collect();
    if words.len() < 30 {
        return None;
    }
    let (best, hits) = STOPWORDS
        .iter()
        .map(|(code, list)| (code, words.iter().filter(|w| list.contains(&w.as_str())).count()))
        .max_by_key(|(_, n)| *n)?;
    (hits * 100 / words.len() >= 8).then(|| Language::from_code2(best)).flatten()
}

/// What has to be done to the stored rows of a media file so that they are what was found. The
/// rows that are right are left alone, and keep their ids: a page left open still names them.
struct Changes<M> {
    added: Vec<M>,
    changed: Vec<M>,
    removed: Vec<M>,
}

impl<M: Clone + PartialEq> Changes<M> {
    /// `merge` gives the new form of a stored row when a found one is about the same subtitle.
    fn between(mut stored: Vec<M>, found: &[M], merge: impl Fn(&M, &M) -> Option<M>) -> Self {
        let (mut added, mut changed) = (Vec::new(), Vec::new());
        for new in found {
            match stored.iter().enumerate().find_map(|(at, old)| Some((at, merge(old, new)?))) {
                Some((at, merged)) => {
                    if stored.remove(at) != merged {
                        changed.push(merged);
                    }
                }
                None => added.push(new.clone()),
            }
        }
        Self { added, changed, removed: stored }
    }

    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// `foreign` are the rows whose file was changed outside Mediarr: it is not the provider's any
/// more. `moved` are those of [`moved_rows`].
fn merged_track(
    old: &file::Model,
    new: &file::Model,
    foreign: &HashSet<i64>,
    moved: &HashMap<i64, String>,
) -> Option<file::Model> {
    let path = moved.get(&old.id).or(old.path.as_ref());
    if path != new.path.as_ref() || old.embedded_track != new.embedded_track {
        return None;
    }
    let same = new.path.is_some() && !foreign.contains(&old.id);
    Some(file::Model {
        id: old.id,
        added_at: old.added_at,
        provider: old.provider.clone().filter(|_| same),
        score: old.score.filter(|_| same),
        ..new.clone()
    })
}

fn merged_wanted(old: &wanted::Model, new: &wanted::Model) -> Option<wanted::Model> {
    if old.language != new.language || old.forced != new.forced || old.hi != new.hi {
        return None;
    }
    Some(wanted::Model {
        id: old.id,
        added_at: old.added_at,
        first_search_at: old.first_search_at,
        last_search_at: old.last_search_at,
        searches: old.searches,
        ..new.clone()
    })
}

async fn stored_rows<C: ConnectionTrait>(
    conn: &C,
    media_file_id: i64,
) -> Result<(Vec<file::Model>, Vec<wanted::Model>)> {
    let tracks = file::Entity::find().filter(file::Column::MediaFileId.eq(media_file_id)).all(conn).await?;
    let open = wanted::Entity::find().filter(wanted::Column::MediaFileId.eq(media_file_id)).all(conn).await?;
    Ok((tracks, open))
}

/// The stored rows of providers' subtitles whose files were renamed or moved, as they are with
/// their video, each with the new path: that of a file which has no row yet and is the same by its
/// language, marks, kind, size and time. The old file can still be there: a move to another disk
/// deletes it only after the library knows the new folder.
async fn moved_rows<C: ConnectionTrait>(
    conn: &C,
    tracks: &[file::Model],
    found: &[file::Model],
    on_disk: &HashMap<String, Stamp>,
) -> Result<HashMap<i64, String>> {
    let left: HashMap<i64, &file::Model> = tracks
        .iter()
        .filter(|t| t.provider.is_some() && t.path.as_ref().is_some_and(|path| !on_disk.contains_key(path)))
        .map(|t| (t.id, t))
        .collect();
    let mut moved = HashMap::new();
    if left.is_empty() {
        return Ok(moved);
    }
    let known: HashSet<&str> = tracks.iter().filter_map(|t| t.path.as_deref()).collect();
    let mut new: Vec<&file::Model> =
        found.iter().filter(|f| f.path.as_deref().is_some_and(|path| !known.contains(path))).collect();
    let rows = written::Entity::find()
        .filter(written::Column::Id.is_in(left.keys().copied()))
        .order_by_asc(written::Column::Id)
        .all(conn)
        .await?;
    for row in rows {
        let Some(old) = left.get(&row.id) else { continue };
        let same = |f: &&file::Model| {
            (&f.language, f.forced, f.hi, &f.codec) == (&old.language, old.forced, old.hi, &old.codec)
                && f.path.as_ref().and_then(|path| on_disk.get(path)).is_some_and(|stamp| stamp.is_of(&row))
        };
        if let Some(at) = new.iter().position(same)
            && let Some(path) = new.swap_remove(at).path.clone()
        {
            moved.insert(row.id, path);
        }
    }
    Ok(moved)
}

/// Of the stored rows that name a provider or a score, those whose file is not as it was
/// written. The time of a file that has none noted yet is noted.
async fn foreign_rows<C: ConnectionTrait>(
    conn: &C,
    tracks: &[file::Model],
    on_disk: &HashMap<String, Stamp>,
    moved: &HashMap<i64, String>,
) -> Result<HashSet<i64>> {
    let marked: Vec<i64> =
        tracks.iter().filter(|t| t.provider.is_some() || t.score.is_some()).map(|t| t.id).collect();
    let mut foreign = HashSet::new();
    if marked.is_empty() {
        return Ok(foreign);
    }
    for row in written::Entity::find().filter(written::Column::Id.is_in(marked)).all(conn).await? {
        match moved.get(&row.id).or(row.path.as_ref()).and_then(|path| on_disk.get(path)) {
            Some(stamp) if stamp.is_of(&row) => {
                if row.modified.is_none() {
                    written::Entity::update_many()
                        .col_expr(written::Column::Modified, Expr::value(stamp.modified))
                        .filter(written::Column::Id.eq(row.id))
                        .exec(conn)
                        .await?;
                }
            }
            _ => {
                foreign.insert(row.id);
            }
        }
    }
    Ok(foreign)
}

/// How often each letter of a script occurs in a text, to tell apart the languages that write
/// it by the letters only some of them have.
struct Letters {
    counts: HashMap<char, usize>,
    all: usize,
}

impl Letters {
    fn of(text: &str, script: std::ops::RangeInclusive<char>) -> Self {
        let mut counts: HashMap<char, usize> = HashMap::new();
        let mut all = 0;
        for c in text.chars().take(20_000).filter(|c| script.contains(c)) {
            *counts.entry(c.to_lowercase().next().unwrap_or(c)).or_default() += 1;
            all += 1;
        }
        Self { counts, all }
    }

    fn count(&self, letters: &str) -> usize {
        letters.chars().filter_map(|c| self.counts.get(&c)).sum()
    }

    /// Whether these letters are at least one in `one_in`: a name or a quoted word of a
    /// neighbouring language does not make the whole text that language.
    fn has(&self, letters: &str, one_in: usize) -> bool {
        let count = self.count(letters);
        count > 0 && count * one_in >= self.all
    }
}

/// The language of Cyrillic text; Russian when no letter says otherwise.
fn cyrillic_language(text: &str) -> &'static str {
    let found = Letters::of(text, '\u{400}'..='\u{4ff}');
    let has = |letters| found.has(letters, 400);
    if has("ў") {
        if has("қҳ") { "uz" } else { "be" }
    } else if has("єїґ") {
        "uk"
    } else if has("ј") {
        if found.count("ѓќѕ") > found.count("ћђ") { "mk" } else { "sr" }
    } else if has("ұ") {
        "kk"
    } else if has("өү") && !has("әҗ") {
        if has("ң") { "ky" } else { "mn" }
    } else if !has("ыэ") && found.has("ъ", 100) {
        // Russian has the hard sign too, a few times in a whole film.
        "bg"
    } else {
        "ru"
    }
}

/// The language of text in Arabic script; Arabic when no letter says otherwise.
fn arabic_language(text: &str) -> &'static str {
    let found = Letters::of(text, '\u{600}'..='\u{6ff}');
    // Urdu, Pashto and Sorani Kurdish have letters of their own. Persian adds four to the
    // Arabic alphabet, which Urdu and Pashto write as well.
    if found.has("ٹڑںے", 400) {
        "ur"
    } else if found.has("ټډړښڼۍ", 400) {
        "ps"
    } else if found.has("ڕڵێ", 400) {
        "ku"
    } else if found.has("پچژگ", 100) {
        "fa"
    } else {
        "ar"
    }
}

/// Runs a step, `None` when it crashed: an odd answer of a provider or an odd subtitle must not
/// end a search through the whole library.
async fn guarded<T>(step: impl Future<Output = T>) -> Option<T> {
    std::panic::AssertUnwindSafe(step).catch_unwind().await.ok()
}

fn is_subtitle_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or_default();
    SubFormat::from_extension(ext).is_some() || ext == "sub" || ext == "idx" || ext == "sup"
}

/// `.txt` and `.mpl` hold MPL2 and TMPlayer subtitles, which keep those names, and notes of any
/// kind: only their text tells which.
fn may_be_subtitle_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".txt") || lower.ends_with(".mpl")
}

impl Subtitles {
    pub(crate) fn require_files(&self) -> Arc<dyn crate::media::MediaFiles> {
        self.inner.files.clone()
    }

    pub(crate) async fn media(&self, media_file_id: i64) -> Result<SubtitleMedia> {
        self.inner.files.file(media_file_id).await?.ok_or_else(|| {
            Error::not_found(format!("media file {media_file_id} (or its media type has no subtitles)"))
        })
    }

    /// Refuses while safe mode is on what would end in writing a subtitle for this media file,
    /// before a provider or a translator is asked: what they give counts against the account's
    /// allowance, which another program may still be using.
    fn writable(&self, media: &SubtitleMedia) -> Result<()> {
        self.core().fs().check(Mutation::Write, &media.path)?;
        Ok(())
    }

    // ----- what media files have ------------------------------------------------------------

    /// What ffprobe found in a media file, kept while the file does not change.
    pub(crate) async fn probe(&self, media: &SubtitleMedia) -> Option<Probe> {
        // A .strm file points at a stream elsewhere: there is nothing in it to probe.
        if is_strm(media) {
            return None;
        }
        let fs = self.core().fs();
        let meta = fs.metadata(&media.path).await.ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let size = meta.len() as i64;
        let kept = match probe::Entity::find_by_id(media.file_id).one(self.db().conn()).await {
            Ok(Some(row))
                if row.size == size
                    && row.modified == modified
                    && row.path == media.path.display().to_string() =>
            {
                serde_json::from_value::<Probe>(row.data).ok()
            }
            _ => None,
        };
        let wants_mediainfo = self.settings().embedded_parser == crate::settings::EmbeddedParser::Mediainfo;
        if kept.as_ref().is_some_and(|k| k.mediainfo == wants_mediainfo) {
            return kept;
        }
        let tools = self.tools().await;
        // Without mediainfo there is nothing more to learn than what is kept.
        if kept.is_some() && wants_mediainfo && tools.mediainfo.is_none() {
            return kept;
        }
        let Some(ffprobe) = tools.ffprobe else { return kept };
        let mut found = match embedded::probe(fs, &ffprobe, &media.path).await {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(path = %media.path.display(), %error, "media file not probed");
                return kept;
            }
        };
        if wants_mediainfo && let Some(mediainfo) = &tools.mediainfo {
            embedded::refine_with_mediainfo(fs, mediainfo, &media.path, &mut found).await;
            found.mediainfo = true;
        }
        let row = probe::ActiveModel {
            media_file_id: Set(media.file_id),
            path: Set(media.path.display().to_string()),
            size: Set(size),
            modified: Set(modified),
            data: Set(serde_json::to_value(&found).unwrap_or_default()),
            probed_at: Set(mediarr_db::now()),
        };
        let exists =
            probe::Entity::find_by_id(media.file_id).one(self.db().conn()).await.ok().flatten().is_some();
        let saved = if exists {
            row.update(self.db().conn()).await.map(|_| ())
        } else {
            row.insert(self.db().conn()).await.map(|_| ())
        };
        if let Err(error) = saved {
            tracing::debug!(%error, "media probe not kept");
        }
        Some(found)
    }

    /// The external subtitle files of a media file: beside it, and in the subtitle folder.
    /// `None` when the media file is not there.
    async fn external_files(
        &self,
        media: &SubtitleMedia,
        settings: &SubtitleSettings,
    ) -> Option<Vec<(PathBuf, SubLang, Stamp)>> {
        let fs = self.core().fs();
        let stem = media.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let beside = media.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut listed = fs.read_dir(&beside).await.ok()?;
        // Videos beside this one whose longer names start with its name: theirs are not ours.
        let longer: Vec<String> = listed
            .iter()
            .filter(|e| e.is_file && is_media(ReleaseKind::Movie, &e.path))
            .filter_map(|e| e.path.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .filter(|other| other.len() > stem.len() && other.starts_with(&stem))
            .collect();
        let folder = output::folder_for(&media.path, settings);
        // Videos of other folders have their subtitles in such a folder too, and are not seen here.
        let shared = !folder.starts_with(&beside) || folder.components().any(|c| c == Component::ParentDir);
        if folder != beside {
            listed.extend(fs.read_dir(&folder).await.unwrap_or_default());
        }
        let mut out = Vec::new();
        for entry in listed.into_iter().filter(|e| e.is_file) {
            let name = entry.file_name.to_string_lossy().into_owned();
            let by_text = may_be_subtitle_file(&name);
            let shared = shared && entry.path.parent() != Some(beside.as_path());
            if !(by_text || is_subtitle_file(&name))
                || !is_named_for(&stem, &name, shared)
                || longer.iter().any(|other| is_named_for(other, &name, shared))
            {
                continue;
            }
            let stamp = self.stamp(&entry.path).await.unwrap_or_default();
            let mut text = None;
            if by_text {
                text = self.text_of(&entry.path, stamp.size).await;
                if text.as_deref().and_then(SubFormat::detect).is_none() {
                    continue;
                }
            }
            let rest = name.get(stem.len()..).unwrap_or_default().trim_start_matches('.').to_lowercase();
            let marks: Vec<&str> = rest.split('.').collect();
            let lang = match parse_file_name(&stem, &name) {
                // `Movie.sc.srt` is how Mediarr names a Sardinian subtitle. Releases use `sc`
                // for Simplified Chinese too, which its text shows.
                Some(lang) if lang.code() == "zh" && marks.first() == Some(&"sc") => {
                    if !by_text {
                        text = self.text_of(&entry.path, stamp.size).await;
                    }
                    let chinese = text.as_deref().and_then(detect_language).is_some_and(|l| l.code2 == "zh");
                    let sardinian = !settings.single_language
                        && (!chinese || self.was_saved_as(media, &entry.path, "sc").await);
                    match Language::from_code2("sc") {
                        Some(language) if sardinian => Some(SubLang { language, ..lang }),
                        _ => Some(lang),
                    }
                }
                Some(lang) => Some(lang),
                None => {
                    // No language in the name: told by the text.
                    let forced = marks.iter().any(|m| crate::language::FORCED_MARKS.contains(m));
                    let hi = marks.iter().any(|m| crate::language::HI_MARKS.contains(m));
                    if !by_text {
                        text = self.text_of(&entry.path, stamp.size).await;
                    }
                    let told = text.as_deref().and_then(detect_language);
                    // `Movie.hi.srt` is how Mediarr names a Hindi subtitle, unless its names leave
                    // the language out. With text in another language it is one for the hearing
                    // impaired. Of several, Sonarr puts a number before the language.
                    let named = match marks.as_slice() {
                        [copy, rest @ ..] if copy.parse::<u8>().is_ok() => rest,
                        all => all,
                    };
                    let named_hindi = !settings.single_language && matches!(named, ["hi", _]);
                    if named_hindi
                        && (told.is_none_or(|l| l.code2 == "hi")
                            || self.was_saved_as(media, &entry.path, "hi").await)
                    {
                        Language::from_code2("hi").map(SubLang::plain)
                    } else {
                        told.map(|l| SubLang::new(l, forced, hi && !forced))
                    }
                }
            };
            if let Some(lang) = lang {
                out.push((entry.path.clone(), lang, stamp));
            }
        }
        // Asked last: a rename moves the video before its subtitles, so while it is still here none
        // of those was missed because it had its new name already.
        fs.exists(&media.path).await.then_some(out)
    }

    /// The text of a subtitle file, unless it is too large to be one.
    async fn text_of(&self, path: &Path, size: i64) -> Option<String> {
        if size >= 5 * 1024 * 1024 {
            return None;
        }
        self.core().fs().read(path).await.ok().map(|b| encoding::decode(&b, None).0)
    }

    /// Whether Mediarr saved a subtitle file as one in this language.
    async fn was_saved_as(&self, media: &SubtitleMedia, path: &Path, language: &str) -> bool {
        let saved = history::Entity::find()
            .filter(history::Column::MediaFileId.eq(media.file_id))
            .filter(history::Column::SubtitlesPath.eq(path.display().to_string()))
            .filter(history::Column::Language.eq(language))
            .one(self.db().conn())
            .await;
        matches!(saved, Ok(Some(_)))
    }

    /// Records what subtitles a media file has, and works out which it is missing.
    /// Whether the settings leave a media file out of the automatic searches: a title with an
    /// excluded tag, or a special when specials are excluded.
    pub(crate) fn excluded(settings: &SubtitleSettings, media: &SubtitleMedia) -> bool {
        (settings.exclude_specials && media.kind == MediaKind::Episode && media.season == Some(0))
            || media.series_type.as_deref().is_some_and(|t| {
                settings.excluded_series_types.iter().any(|x| x.trim().eq_ignore_ascii_case(t))
            })
            || media
                .tags
                .iter()
                .any(|t| settings.excluded_tags.iter().any(|x| x.trim().eq_ignore_ascii_case(t.trim())))
    }

    pub async fn index_media(&self, media: &SubtitleMedia) -> Result<Vec<Entry>> {
        let settings = self.settings();
        let (profile, _) = self.profile_of(media).await?;
        // A disk that is not mounted: what is known of the file stays until it is back.
        let Some(external) = self.external_files(media, &settings).await else { return Ok(Vec::new()) };
        let probed = if settings.use_embedded_subs || settings.parse_embedded_audio_track {
            self.probe(media).await
        } else {
            None
        };
        let fallback = Language::from_code2(&settings.default_und_embedded_subtitles_lang);
        let mut embedded_tracks: Vec<(embedded::Stream, SubLang)> = Vec::new();
        if settings.use_embedded_subs
            && let Some(found) = &probed
        {
            for stream in &found.subtitles {
                let codec = stream.codec.as_str();
                if (settings.ignore_pgs_subs && codec == "hdmv_pgs_subtitle")
                    || (settings.ignore_vobsub_subs && codec == "dvd_subtitle")
                    || (settings.ignore_ass_subs && (codec == "ass" || codec == "ssa"))
                {
                    continue;
                }
                if let Some(lang) = embedded::stream_language(stream, fallback) {
                    // Only the tracks in the profile's languages, when the user wants to see no others.
                    let desired = profile
                        .as_ref()
                        .is_none_or(|p| p.items.iter().any(|i| i.language == lang.language.code2));
                    if settings.embedded_subs_show_desired && !desired {
                        continue;
                    }
                    embedded_tracks.push((stream.clone(), lang));
                }
            }
        }
        let now = mediarr_db::now();
        let track = |lang: &SubLang| file::Model {
            id: 0,
            media_file_id: media.file_id,
            title_id: media.title_id,
            language: lang.language.code2.to_string(),
            forced: lang.forced,
            hi: lang.hi,
            path: None,
            size: 0,
            embedded_track: None,
            codec: None,
            provider: None,
            score: None,
            added_at: now,
        };
        let mut rows: Vec<file::Model> = Vec::new();
        for (path, lang, stamp) in &external {
            rows.push(file::Model {
                path: Some(path.display().to_string()),
                size: stamp.size,
                codec: path.extension().map(|e| e.to_string_lossy().to_lowercase()),
                ..track(lang)
            });
        }
        for (stream, lang) in &embedded_tracks {
            rows.push(file::Model {
                embedded_track: Some(stream.index),
                codec: Some(stream.codec.clone()),
                ..track(lang)
            });
        }
        // What the media file has, for the profile.
        let mut present: Vec<SubLang> = external.iter().map(|(_, l, _)| *l).collect();
        present.extend(embedded_tracks.iter().map(|(_, l)| *l));
        let audio: Vec<Language> = {
            let mut tags: Vec<String> = if settings.parse_embedded_audio_track {
                probed.as_ref().map(|p| p.audio.clone()).unwrap_or_default()
            } else {
                media.audio_languages.clone()
            };
            if tags.is_empty() {
                tags = media.audio_languages.clone();
            }
            tags.iter()
                .filter_map(|t| {
                    if t.is_empty() || t.eq_ignore_ascii_case("und") || t.eq_ignore_ascii_case("unknown") {
                        Language::from_code2(&settings.default_und_audio_lang)
                    } else {
                        Language::parse(t)
                    }
                })
                .collect()
        };
        let equals: Vec<(SubLang, SubLang)> =
            settings.language_equals.iter().filter_map(|e| profiles::parse_language_equal(e)).collect();
        let missing = match &profile {
            _ if Self::excluded(&settings, media) => Vec::new(),
            _ if is_strm(media) && !settings.enable_strm_support => Vec::new(),
            Some(profile) => {
                Requirements { profile, audio: &audio, present: &present, equals: &equals }.missing()
            }
            None => Vec::new(),
        };
        let label = media.label();
        let wanted_rows: Vec<wanted::Model> = missing
            .iter()
            .map(|entry| wanted::Model {
                id: 0,
                media_file_id: media.file_id,
                title_id: media.title_id,
                media_type: media.media_type.clone(),
                kind: media.kind.as_str().to_string(),
                language: entry.language.to_string(),
                forced: entry.forced,
                hi: entry.hi == HiMode::Required,
                label: label.clone(),
                added_at: now,
                first_search_at: None,
                last_search_at: None,
                searches: 0,
            })
            .collect();
        // Nothing is written or announced when the rows are right: an index of a whole library
        // would make hundreds of thousands of writes, and every open page read its lists again.
        let on_disk: HashMap<String, Stamp> =
            external.iter().map(|(path, _, stamp)| (path.display().to_string(), *stamp)).collect();
        let (tracks, open) = stored_rows(self.db().conn(), media.file_id).await?;
        let moved = moved_rows(self.db().conn(), &tracks, &rows, &on_disk).await?;
        let foreign = foreign_rows(self.db().conn(), &tracks, &on_disk, &moved).await?;
        if Changes::between(tracks, &rows, |old, new| merged_track(old, new, &foreign, &moved)).is_empty()
            && Changes::between(open, &wanted_rows, merged_wanted).is_empty()
        {
            return Ok(missing);
        }
        let media_file_id = media.file_id;
        let (wanted_changed, history_changed) = self
            .db()
            .write(|txn| {
                let rows = rows.clone();
                let wanted_rows = wanted_rows.clone();
                let on_disk = on_disk.clone();
                async move {
                    // Read again: another run may have written since.
                    let (tracks, open) = stored_rows(&*txn, media_file_id).await?;
                    let moved = moved_rows(&*txn, &tracks, &rows, &on_disk).await?;
                    // The history knows a subtitle by its path.
                    for track in &tracks {
                        let (Some(old), Some(new)) = (&track.path, moved.get(&track.id)) else { continue };
                        history::Entity::update_many()
                            .col_expr(history::Column::SubtitlesPath, Expr::value(new.as_str()))
                            .filter(history::Column::MediaFileId.eq(media_file_id))
                            .filter(history::Column::SubtitlesPath.eq(old.as_str()))
                            .exec(&*txn)
                            .await?;
                    }
                    let foreign = foreign_rows(&*txn, &tracks, &on_disk, &moved).await?;
                    let tracks =
                        Changes::between(tracks, &rows, |old, new| merged_track(old, new, &foreign, &moved));
                    for row in tracks.removed {
                        file::Entity::delete_by_id(row.id).exec(&*txn).await?;
                    }
                    for row in tracks.changed {
                        file::ActiveModel::from(row).reset_all().update(&*txn).await?;
                    }
                    for row in tracks.added {
                        let mut row = file::ActiveModel::from(row).reset_all();
                        row.id = NotSet;
                        row.insert(&*txn).await?;
                    }
                    let open = Changes::between(open, &wanted_rows, merged_wanted);
                    let changed = !open.is_empty();
                    for row in open.removed {
                        wanted::Entity::delete_by_id(row.id).exec(&*txn).await?;
                    }
                    for row in open.changed {
                        wanted::ActiveModel::from(row).reset_all().update(&*txn).await?;
                    }
                    for row in open.added {
                        let mut row = wanted::ActiveModel::from(row).reset_all();
                        row.id = NotSet;
                        row.insert(&*txn).await?;
                    }
                    Ok::<_, Error>((changed, !moved.is_empty()))
                }
            })
            .await?;
        if history_changed {
            self.publish(HISTORY_RESOURCE, Action::Sync, None, &Value::Null);
        }
        self.publish(
            SUBTITLE_RESOURCE,
            Action::Updated,
            Some(media.file_id),
            &json!({"titleId": media.title_id}),
        );
        if wanted_changed {
            self.publish(WANTED_RESOURCE, Action::Sync, None, &Value::Null);
        }
        Ok(missing)
    }

    pub async fn index_title(&self, ctx: &CommandContext, title_id: i64) -> Result<()> {
        for media in self.inner.files.of_title(title_id).await? {
            if ctx.is_cancelled() {
                break;
            }
            self.index_media(&media).await?;
        }
        Ok(())
    }

    /// Looks at every media file of the library again, until `ctx` asks it to stop. Returns how
    /// many it looked at.
    pub async fn index_all(&self, ctx: &CommandContext) -> Result<usize> {
        let all = self.inner.files.all().await?;
        for (done, media) in all.iter().enumerate() {
            if ctx.is_cancelled() {
                return Ok(done);
            }
            if done % 50 == 0 {
                ctx.progress(format!("Indexing subtitles: {done} of {} media file(s)", all.len())).await;
            }
            if let Err(error) = self.index_media(media).await {
                tracing::warn!(path = %media.path.display(), %error, "subtitles of a media file not indexed");
            }
        }
        let known: HashSet<i64> = all.iter().map(|m| m.file_id).collect();
        self.forget_gone(&known).await?;
        Ok(all.len())
    }

    /// Forgets what is kept of media files and titles that are not in the library any more:
    /// removing a title or a version takes its files along without an event for each.
    async fn forget_gone(&self, known: &HashSet<i64>) -> Result<()> {
        let mut kept: BTreeSet<i64> = file::Entity::find()
            .select_only()
            .column(file::Column::MediaFileId)
            .distinct()
            .into_tuple()
            .all(self.db().conn())
            .await?
            .into_iter()
            .collect();
        kept.extend(
            wanted::Entity::find()
                .select_only()
                .column(wanted::Column::MediaFileId)
                .distinct()
                .into_tuple::<i64>()
                .all(self.db().conn())
                .await?,
        );
        for id in kept.into_iter().filter(|id| !known.contains(id)) {
            // It may have arrived since the files were listed.
            if self.inner.files.file(id).await?.is_none() {
                self.forget_media(id).await?;
            }
        }
        // The profiles are read first: a title added meanwhile is then in the list of titles.
        let chosen = title_profile::Entity::find().all(self.db().conn()).await?;
        let mut titles = HashSet::new();
        for media_type in self.core().media_types().descriptors() {
            titles.extend(self.core().library().title_ids(&media_type.id).await?);
        }
        for row in chosen.into_iter().filter(|r| !titles.contains(&r.title_id)) {
            title_profile::Entity::delete_by_id(row.title_id).exec(self.db().conn()).await?;
        }
        Ok(())
    }

    /// Forgets the subtitles of the files a title no longer has, and the profile of a title that
    /// was deleted: its number can be given to the next title. Gives the files that are no longer
    /// where their subtitles are recorded, because the folder of the title was moved.
    pub(crate) async fn prune_title(&self, title_id: i64, deleted: bool) -> Result<BTreeSet<i64>> {
        if deleted {
            title_profile::Entity::delete_by_id(title_id).exec(self.db().conn()).await?;
        }
        let tracks =
            file::Entity::find().filter(file::Column::TitleId.eq(title_id)).all(self.db().conn()).await?;
        let mut kept: BTreeSet<i64> = tracks.iter().map(|r| r.media_file_id).collect();
        kept.extend(
            wanted::Entity::find()
                .filter(wanted::Column::TitleId.eq(title_id))
                .all(self.db().conn())
                .await?
                .into_iter()
                .map(|r| r.media_file_id),
        );
        if kept.is_empty() {
            return Ok(BTreeSet::new());
        }
        let files: HashMap<i64, PathBuf> = self
            .core()
            .files()
            .of_title(title_id)
            .await?
            .into_iter()
            .map(|file| (file.id, PathBuf::from(file.path)))
            .collect();
        for id in kept.into_iter().filter(|id| !files.contains_key(id)) {
            self.forget_media(id).await?;
        }
        let settings = self.settings();
        let mut moved = BTreeSet::new();
        for track in &tracks {
            let (Some(video), Some(path)) = (files.get(&track.media_file_id), &track.path) else { continue };
            let folder = Path::new(path).parent();
            if folder != video.parent() && folder != Some(&output::folder_for(video, &settings)) {
                moved.insert(track.media_file_id);
            }
        }
        Ok(moved)
    }

    /// Forgets the subtitles of a media file that is gone.
    pub async fn forget_media(&self, media_file_id: i64) -> Result<()> {
        self.db()
            .write(|txn| async move {
                file::Entity::delete_many()
                    .filter(file::Column::MediaFileId.eq(media_file_id))
                    .exec(&*txn)
                    .await?;
                wanted::Entity::delete_many()
                    .filter(wanted::Column::MediaFileId.eq(media_file_id))
                    .exec(&*txn)
                    .await?;
                probe::Entity::delete_by_id(media_file_id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.publish(WANTED_RESOURCE, Action::Sync, None, &Value::Null);
        Ok(())
    }

    // ----- providers --------------------------------------------------------------------------

    /// The providers that are enabled and not retired. In order of priority.
    fn switched_on(&self) -> Vec<Arc<dyn Provider>> {
        let config = self.provider_settings();
        // AnimeTosho needs the AniDB number of the episode, which only AniDB itself gives. The
        // other anime providers go by what public lists say.
        let anidb = self.settings().anidb.enabled;
        let mut all: Vec<(i32, &'static str, Arc<dyn Provider>)> = providers::all()
            .into_iter()
            .filter_map(|p| {
                let key = p.info().key;
                let priority = config.providers.get(key).filter(|c| c.enabled)?.priority;
                let works = !FORCED_OFF.contains(&key) && (anidb || !key.starts_with("animetosho"));
                works.then_some((priority, key, p))
            })
            .collect();
        all.sort_by_key(|(priority, key, _)| (*priority, *key));
        all.into_iter().map(|(_, _, provider)| provider).collect()
    }

    /// The providers to ask for a video: switched on, not throttled, and with subtitles of the
    /// video's kind. In order of priority.
    async fn usable(&self, kind: MediaKind) -> Result<(Vec<(Arc<dyn Provider>, Arc<Cx>)>, Vec<String>)> {
        let config = self.provider_settings();
        let settings = self.settings();
        let secrets = self.secrets();
        let tools = self.tools().await;
        let throttled = self.inner.pool.throttled().await?;
        let mut out = Vec::new();
        let mut skipped = Vec::new();
        for provider in self.switched_on() {
            let info = provider.info();
            if !info.kinds.contains(&kind) {
                continue;
            }
            if let Some(until) = throttled.get(info.key) {
                skipped.push(format!("{} (until {})", info.name, until.format("%Y-%m-%d %H:%M")));
                continue;
            }
            let cx = self.inner.pool.context(provider.as_ref(), &config, &settings, &secrets, &tools);
            out.push((provider, cx));
        }
        Ok((out, skipped))
    }

    /// Asks the providers for a media file's video in some languages. Failures are recorded (and
    /// throttle the provider) and named in the answers.
    pub(crate) async fn search_providers(
        &self,
        media: &SubtitleMedia,
        video: &Video,
        languages: &[SubLang],
    ) -> Result<Answers> {
        let settings = self.settings();
        let (usable, paused) = self.usable(video.kind).await?;
        let reached = if usable.is_empty() && !paused.is_empty() {
            Reached::AllPaused
        } else if usable.iter().any(|(p, _)| languages.iter().any(|l| p.info().has(l))) {
            Reached::Asked
        } else {
            Reached::Nobody
        };
        let mut video = video.clone();
        if reached == Reached::Asked {
            video.info_url = self.inner.files.info_url(media).await;
        }
        let strm = video.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("strm"));
        if usable.iter().any(|(p, _)| p.info().integration == Some("anidb")) {
            // AniDB itself is only asked when the user turned it on.
            let mut anidb = settings.anidb.clone();
            if !anidb.enabled {
                anidb.client.clear();
            }
            if let Err(error) =
                crate::anidb::refine(self.core().http(), &self.inner.anidb, &anidb, &mut video).await
            {
                tracing::warn!(%error, "the anime ids were not found");
            }
        }
        if !settings.skip_hashing && !strm {
            let mut families: Vec<&'static str> =
                usable.iter().flat_map(|(p, _)| p.info().hashes.to_vec()).collect();
            families.sort_unstable();
            families.dedup();
            video.compute_hashes(self.core().fs(), &families).await;
        }
        let video = Arc::new(video);
        let tasks = usable.into_iter().map(|(provider, cx)| {
            let video = video.clone();
            let info = provider.info();
            let wanted: Vec<SubLang> = languages.iter().copied().filter(|l| info.has(l)).collect();
            async move {
                if wanted.is_empty() {
                    return (info, Ok((Vec::new(), wanted)));
                }
                let search =
                    tokio::time::timeout(Duration::from_secs(180), provider.search(&cx, &video, &wanted));
                let result = match guarded(search).await {
                    Some(Ok(result)) => result,
                    Some(Err(_)) => {
                        Err(cx.err(crate::error::ProviderErrorKind::Timeout, "the search took too long"))
                    }
                    None => Err(cx.err(
                        crate::error::ProviderErrorKind::Other,
                        "the search stopped unexpectedly (internal error)",
                    )),
                };
                (info, result.map(|found| (found, wanted)))
            }
        });
        let results: Vec<_> = if settings.multithreading {
            futures_util::future::join_all(tasks).await
        } else {
            let mut out = Vec::new();
            for task in tasks {
                out.push(task.await);
            }
            out
        };
        let mut found = Vec::new();
        let mut failures = Vec::new();
        for (info, result) in results {
            match result {
                Ok((mut list, wanted)) => {
                    list.retain(|f| wanted.iter().any(|w| w.language.code2 == f.language));
                    let mut seen = HashSet::new();
                    list.retain(|f| {
                        seen.insert((f.id.clone(), f.language.clone(), f.forced, f.hearing_impaired))
                    });
                    for f in &mut list {
                        f.hash_verifiable |= info.hash_verifiable;
                        f.hi_verifiable |= info.hi_verifiable;
                    }
                    // One with none of the languages was not asked.
                    if !wanted.is_empty() {
                        let _ = self.inner.pool.succeeded(info.key, false).await;
                    }
                    found.extend(list);
                }
                Err(error) => {
                    failures.push(format!("{}: {}", info.name, error.message));
                    let _ = self.inner.pool.failed(&error).await;
                }
            }
        }
        Ok(Answers { found, failures, paused, reached })
    }

    /// Downloads a find through its provider.
    pub(crate) async fn download_found(&self, found: &Found) -> Result<Vec<u8>> {
        let provider = providers::by_key(&found.provider)
            .ok_or_else(|| Error::not_found(format!("subtitle provider {}", found.provider)))?;
        let config = self.provider_settings();
        let cx = self.inner.pool.context(
            provider.as_ref(),
            &config,
            &self.settings(),
            &self.secrets(),
            &self.tools().await,
        );
        let result = guarded(provider.download(&cx, found)).await.unwrap_or_else(|| {
            Err(cx.err(
                crate::error::ProviderErrorKind::Other,
                "the download stopped unexpectedly (internal error)",
            ))
        });
        match result {
            Ok(bytes) if !bytes.is_empty() => {
                let _ = self.inner.pool.succeeded(&found.provider, true).await;
                Ok(bytes)
            }
            // One empty file, and no refusal of the provider.
            Ok(_) => Err(Error::Unavailable(format!("{}: the download was empty", found.provider))),
            Err(error) => {
                let _ = self.inner.pool.failed(&error).await;
                Err(Error::Provider(error))
            }
        }
    }

    /// The score of a find for a video, with its matches.
    pub(crate) fn score_of(
        &self,
        settings: &SubtitleSettings,
        video: &Video,
        found: &Found,
        hi_wanted: bool,
    ) -> (i32, i32, Vec<String>, Vec<String>) {
        let mut matches = Self::claimed_matches(video, found);
        let (score, without_hash) = score::compute_score(
            &settings.scores,
            &mut matches,
            Scored { hash_verifiable: found.hash_verifiable, hearing_impaired: found.hearing_impaired },
            video,
            Some(hi_wanted),
        );
        let keys: &[&str] = if video.is_movie() { score::MOVIE_KEYS } else { score::EPISODE_KEYS };
        let matched: Vec<String> =
            keys.iter().filter(|k| matches.contains(**k)).map(|k| k.to_string()).collect();
        let not_matched: Vec<String> =
            keys.iter().filter(|k| !matches.contains(**k) && **k != "hash").map(|k| k.to_string()).collect();
        (score, without_hash, matched, not_matched)
    }

    /// What a find says it matches: the provider's claims and what its release names tell.
    fn claimed_matches(video: &Video, found: &Found) -> Matches {
        let mut matches = found.matches.clone();
        if !found.own_matches {
            matches.extend(crate::providers::util::release_matches(video, &found.releases));
        }
        matches
    }

    /// Whether a find is acceptable for a wanted entry (Bazarr's `download_best_subtitles`
    /// checks).
    fn fits(found: &Found, entry: &Entry) -> bool {
        if found.language != entry.language {
            return false;
        }
        if found.forced != entry.forced {
            return false;
        }
        match entry.hi {
            // Without the mark it would be saved as the regular one, and the entry stay missing.
            HiMode::Required if !found.hearing_impaired => return false,
            HiMode::Excluded if found.hi_verifiable && found.hearing_impaired => return false,
            _ => {}
        }
        true
    }

    /// Whether a find for an episode is known to be for that episode; `matched` is what the
    /// score counted. It is judged by what the find claims, not by what the score adds to that:
    /// the score takes an IMDb id for the season and episode too, and it is often the series'.
    /// A hash proves the episode where the score accepted it; one that cannot be checked is
    /// taken as it is.
    fn episode_verified(video: &Video, found: &Found, matched: &[String]) -> bool {
        if !video.is_episode() {
            return true;
        }
        let claimed = Self::claimed_matches(video, found);
        if !found.hash_verifiable && claimed.contains("hash") {
            return true;
        }
        let numbered = claimed.contains("season")
            && claimed.contains("episode")
            && ["series", "imdb_id", "series_imdb_id"].iter().any(|k| claimed.contains(*k));
        // The episode's own TheTVDB id names it without numbers.
        numbered || claimed.contains("tvdb_id") || matched.iter().any(|m| m == "hash")
    }

    // ----- automatic search -------------------------------------------------------------------

    /// Searches for the subtitles a media file is missing and downloads the best of each.
    /// Returns what was downloaded.
    pub async fn search_media(&self, media: &SubtitleMedia, on_import: bool) -> Result<Vec<String>> {
        Ok(self.search_missing(media, on_import).await?.0)
    }

    /// [`Self::search_media`], saying how far the search got. It only counts as a search of the
    /// wanted entries when a provider was asked.
    async fn search_missing(&self, media: &SubtitleMedia, on_import: bool) -> Result<(Vec<String>, Reached)> {
        let _alone = self.inner.searched.take(media.file_id).await;
        let _slot = self.inner.jobs.take(self.settings().concurrent_jobs).await;
        let missing = self.index_media(media).await?;
        if missing.is_empty() {
            return Ok((Vec::new(), Reached::NothingMissing));
        }
        let (profile, _) = self.profile_of(media).await?;
        let Some(profile) = profile else { return Ok((Vec::new(), Reached::NothingMissing)) };
        self.writable(media)?;
        let settings = self.settings();
        let video = Video::from_media(media, settings.use_scene_name);
        let (downloaded, reached) =
            self.search_entries(media, &video, &profile, &missing, None, on_import).await?;
        if reached != Reached::Asked {
            return Ok((downloaded, reached));
        }
        let now = mediarr_db::now();
        for row in wanted::Entity::find()
            .filter(wanted::Column::MediaFileId.eq(media.file_id))
            .all(self.db().conn())
            .await?
        {
            let mut active: wanted::ActiveModel = row.clone().into();
            active.last_search_at = Set(Some(now));
            active.first_search_at = Set(row.first_search_at.or(Some(now)));
            active.searches = Set(row.searches + 1);
            active.update(self.db().conn()).await?;
        }
        Ok((downloaded, reached))
    }

    /// Searches for some entries and downloads the best find of each that scores at least
    /// the minimum (or, for an upgrade, more than the score given, in place of the subtitle of
    /// the history record).
    async fn search_entries(
        &self,
        media: &SubtitleMedia,
        video: &Video,
        profile: &SubtitleProfile,
        entries: &[Entry],
        upgrade: Option<(i32, &history::Model)>,
        on_import: bool,
    ) -> Result<(Vec<String>, Reached)> {
        let settings = self.settings();
        let languages: Vec<SubLang> = entries.iter().filter_map(Entry::search_lang).collect();
        if languages.is_empty() {
            return Ok((Vec::new(), Reached::NothingMissing));
        }
        let Answers { found, failures, reached, .. } =
            self.search_providers(media, video, &languages).await?;
        // Nobody looked, so there is nothing to translate in a provider's place either.
        if reached == Reached::AllPaused {
            return Ok((Vec::new(), reached));
        }
        for failure in &failures {
            tracing::info!(file = %media.label(), "subtitle search: {failure}");
        }
        let movie = video.is_movie();
        let minimum_percent =
            if movie { settings.minimum_score_movie } else { settings.minimum_score_episode };
        let minimum = score::minimum_points(&settings.scores, movie, minimum_percent);
        let providers = self.provider_settings().providers;
        let priorities: HashMap<String, i32> =
            providers.iter().map(|(k, c)| (k.clone(), c.priority)).collect();
        // The provider whose finds go before all others, when the user wants tracks of the media
        // file preferred.
        let preferred = providers
            .get("embeddedsubtitles")
            .and_then(|c| c.values.get("prefer_embedded"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
            .then_some("embeddedsubtitles");
        let tracks = match upgrade {
            Some(_) => {
                file::Entity::find()
                    .filter(file::Column::MediaFileId.eq(media.file_id))
                    .all(self.db().conn())
                    .await?
            }
            None => Vec::new(),
        };
        let mut downloaded = Vec::new();
        // Providers that refused a download in this search.
        let mut refused: HashSet<String> = HashSet::new();
        for entry in entries {
            // A subtitle written for an earlier entry may leave nothing to get for this one: the
            // cutoff is met, or one of a group that any one will do.
            if upgrade.is_none() && !downloaded.is_empty() && !self.still_wanted(media.file_id, entry).await?
            {
                continue;
            }
            let hi_wanted = entry.hi == HiMode::Required;
            let mut candidates: Vec<Candidate> = Vec::new();
            for f in &found {
                let (score, without_hash, matched, not_matched) =
                    self.score_of(&settings, video, f, hi_wanted);
                if !Self::fits(f, entry) {
                    continue;
                }
                if !Self::episode_verified(video, f, &matched) {
                    continue;
                }
                if !profiles::release_allowed(
                    &f.release_info(),
                    &profile.must_contain,
                    &profile.must_not_contain,
                ) {
                    continue;
                }
                if f.provider == "whisperai" {
                    continue;
                }
                candidates.push((score, without_hash, f.clone(), matched, not_matched));
            }
            let floor = match upgrade {
                Some((current, _)) => current.max(minimum) + 1,
                None => minimum,
            };
            candidates.retain(|c| c.0 >= floor);
            let first = |provider: &str| preferred == Some(provider);
            candidates.sort_by(|a, b| {
                first(&b.2.provider).cmp(&first(&a.2.provider)).then(b.0.cmp(&a.0)).then(b.1.cmp(&a.1)).then(
                    priorities
                        .get(&a.2.provider)
                        .copied()
                        .unwrap_or(0)
                        .cmp(&priorities.get(&b.2.provider).copied().unwrap_or(0)),
                )
            });
            let mut done = false;
            // Whether subtitles of these marks can be written, for the finds that share them.
            let mut places: HashMap<SubLang, bool> = HashMap::new();
            for (score, _, f, matched, not_matched) in candidates {
                // The subtitle that is there already, which would count as better only because
                // the rules it is scored by have changed since.
                if upgrade.is_some_and(|(_, old)| {
                    old.provider.as_deref() == Some(f.provider.as_str())
                        && old.subtitle_id.as_deref() == Some(f.id.as_str())
                }) {
                    continue;
                }
                // Asking a provider that has refused for its other finds counts against the
                // account and can prolong a ban.
                if self.left_alone(&f.provider, &refused).await?
                    || self.is_blacklisted(&f.provider, &f.id).await?
                {
                    continue;
                }
                let lang = entry_lang(entry, &f);
                if upgrade.is_some_and(|(_, old)| !can_replace(&settings, media, profile, &tracks, old, lang))
                {
                    continue;
                }
                let placed = match places.get(&lang) {
                    Some(placed) => *placed,
                    None => {
                        let old = upgrade.map(|(_, old)| old);
                        let placed = self.has_place(media, profile, lang, old).await?;
                        places.insert(lang, placed);
                        placed
                    }
                };
                if !placed {
                    continue;
                }
                let origin = Origin {
                    action: if upgrade.is_some() {
                        HistoryAction::Upgraded
                    } else {
                        HistoryAction::Downloaded
                    },
                    found: Some(f.clone()),
                    score: Some(score),
                    matched,
                    not_matched,
                    replaces: upgrade.map(|(_, old)| old.clone()),
                    automatic: true,
                };
                let saved = match self.download_noting(&f, &mut refused).await {
                    Ok(bytes) => {
                        self.save_found(media, video, bytes, lang, profile.original_format, origin).await
                    }
                    Err(error) => Err(error),
                };
                match saved {
                    Ok(saved) => {
                        downloaded.push(saved.message);
                        done = true;
                        break;
                    }
                    Err(error) => {
                        tracing::warn!(provider = %f.provider, file = %media.label(), %error, "subtitle not downloaded");
                        if error.is_safe_mode() {
                            return Err(error);
                        }
                        // Another find could not take the place of the old subtitle either.
                        if matches!(error, Error::Conflict(_)) {
                            break;
                        }
                    }
                }
            }
            if !done && upgrade.is_none() {
                let fallback_on =
                    if movie { settings.whisper_fallback.movies } else { settings.whisper_fallback.episodes };
                if fallback_on && (!on_import || settings.whisper_fallback.on_import) {
                    // A transcript holds all the speech: it is no forced subtitle, and not one for
                    // the hearing impaired.
                    let whisper = found.iter().find(|f| f.provider == "whisperai" && Self::fits(f, entry));
                    if let Some(f) = whisper
                        && !self.left_alone(&f.provider, &refused).await?
                        && self.has_place(media, profile, entry_lang(entry, f), None).await?
                    {
                        let (score, _, matched, not_matched) = self.score_of(&settings, video, f, hi_wanted);
                        let origin = Origin {
                            action: HistoryAction::Downloaded,
                            found: Some(f.clone()),
                            score: Some(score),
                            matched,
                            not_matched,
                            replaces: None,
                            automatic: true,
                        };
                        let lang = entry_lang(entry, f);
                        let saved = match self.download_noting(f, &mut refused).await {
                            Ok(bytes) => {
                                let original = profile.original_format;
                                self.save_found(media, video, bytes, lang, original, origin).await
                            }
                            Err(error) => Err(error),
                        };
                        match saved {
                            Ok(saved) => {
                                downloaded.push(saved.message);
                                done = true;
                            }
                            Err(error) => {
                                tracing::warn!(file = %media.label(), %error, "no subtitle from speech");
                            }
                        }
                    }
                }
            }
            if !done
                && upgrade.is_none()
                && settings.translation.fallback_enabled
                && let Ok(Some(message)) = self.translate_fallback(media, entry).await
            {
                downloaded.push(message);
            }
        }
        Ok((downloaded, reached))
    }

    /// Whether a find in this language could be written, asked before it is downloaded: that
    /// counts against the account's allowance. In its own format the find's name is only known
    /// once it is there.
    async fn has_place(
        &self,
        media: &SubtitleMedia,
        profile: &SubtitleProfile,
        lang: SubLang,
        replaces: Option<&history::Model>,
    ) -> Result<bool> {
        if profile.original_format {
            return Ok(true);
        }
        let old = replaces.and_then(|old| old.subtitles_path.as_deref());
        match self.place_for(media, &lang, SubFormat::Srt, old, true).await {
            Ok(_) => Ok(true),
            Err(Error::Conflict(why)) => {
                tracing::warn!(file = %media.label(), "no {} subtitle downloaded: {why}", lang.label());
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// The file a subtitle is to be written as. One name can mean two languages (`Movie.hi.srt`
    /// is Hindi, and an English subtitle for the hearing impaired), or none when the settings
    /// leave the language out: the subtitle of another language that lies there keeps its place,
    /// and this one gets its other name. Without one, or when a file lies there that was not there
    /// when it was looked for, an `automatic` download is refused. What a person asked for is
    /// written all the same, and a subtitle Mediarr downloaded can be downloaded again.
    /// `old` is the file that is to be replaced.
    async fn place_for(
        &self,
        media: &SubtitleMedia,
        lang: &SubLang,
        format: SubFormat,
        old: Option<&str>,
        automatic: bool,
    ) -> Result<PathBuf> {
        let settings = self.settings();
        let usual = output::subtitle_path(&media.path, lang, format, &settings);
        let other = output::other_subtitle_path(&media.path, lang, format, &settings);
        for path in std::iter::once(usual.clone()).chain(other) {
            let text = path.display().to_string();
            let Some(stamp) = self.stamp(&path).await else { return Ok(path) };
            let row = written::Entity::find()
                .filter(written::Column::MediaFileId.eq(media.file_id))
                .filter(written::Column::Path.eq(text.as_str()))
                .one(self.db().conn())
                .await?;
            let downloaded = row.as_ref().is_some_and(|r| r.provider.is_some() && stamp.is_of(r));
            if downloaded || old == Some(text.as_str()) {
                return Ok(path);
            }
            let foreign =
                row.is_some_and(|r| r.language != lang.code() || r.forced != lang.forced || r.hi != lang.hi);
            if !foreign {
                if automatic {
                    break;
                }
                return Ok(path);
            }
        }
        if automatic {
            return Err(Error::Conflict(format!("{} is another subtitle and stays", usual.display())));
        }
        Ok(usual)
    }

    /// [`Self::download_found`] for a search, remembering a provider that refuses.
    async fn download_noting(&self, found: &Found, refused: &mut HashSet<String>) -> Result<Vec<u8>> {
        let bytes = self.download_found(found).await;
        // One file that is missing or damaged says nothing about the provider's others.
        if let Err(Error::Provider(error)) = &bytes
            && error.kind != crate::error::ProviderErrorKind::SubtitleUnavailable
        {
            refused.insert(found.provider.clone());
        }
        bytes
    }

    /// Whether the search passes a provider over: it refused a download already, or has been
    /// paused since it answered.
    async fn left_alone(&self, provider: &str, refused: &HashSet<String>) -> Result<bool> {
        Ok(refused.contains(provider) || self.inner.pool.throttled().await?.contains_key(provider))
    }

    /// Whether a media file is still missing an entry, as of when it was last indexed.
    async fn still_wanted(&self, media_file_id: i64, entry: &Entry) -> Result<bool> {
        Ok(wanted::Entity::find()
            .filter(wanted::Column::MediaFileId.eq(media_file_id))
            .filter(wanted::Column::Language.eq(entry.language))
            .filter(wanted::Column::Forced.eq(entry.forced))
            .filter(wanted::Column::Hi.eq(entry.hi == HiMode::Required))
            .one(self.db().conn())
            .await?
            .is_some())
    }

    /// Translates a subtitle the media file has in the fallback language into a language no
    /// provider had.
    async fn translate_fallback(&self, media: &SubtitleMedia, entry: &Entry) -> Result<Option<String>> {
        let settings = self.settings();
        let source = settings.translation.fallback_source_language.clone();
        if source.is_empty() || source == entry.language {
            return Ok(None);
        }
        let tracks = file::Entity::find()
            .filter(file::Column::MediaFileId.eq(media.file_id))
            .filter(file::Column::Language.eq(source))
            .all(self.db().conn())
            .await?;
        // A translation has the lines of what it was made from: all of them give no forced
        // subtitle, and none for the hearing impaired comes out of regular ones.
        let Some(track) = tracks
            .into_iter()
            .find(|t| t.path.is_some() && t.forced == entry.forced && (entry.hi != HiMode::Required || t.hi))
        else {
            return Ok(None);
        };
        let Some(target) = entry.search_lang() else { return Ok(None) };
        let result = self.translate(track.id, &target.key(), true).await?;
        Ok(Some(result.message))
    }

    /// Searches every media file of a title for what it is missing, until `ctx` asks it to stop.
    pub async fn search_title(&self, ctx: &CommandContext, title_id: i64) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for media in self.inner.files.of_title(title_id).await? {
            if ctx.is_cancelled() {
                break;
            }
            out.extend(self.search_media(&media, false).await?);
        }
        Ok(out)
    }

    pub async fn search_file(&self, media_file_id: i64, on_import: bool) -> Result<Vec<String>> {
        let media = self.media(media_file_id).await?;
        if on_import && Self::excluded(&self.settings(), &media) {
            return Ok(Vec::new());
        }
        self.search_media(&media, on_import).await
    }

    /// Searches for every missing subtitle of media files (of monitored ones only, unless the
    /// settings say otherwise: Bazarr's wanted search),
    /// leaving those not found for long to be searched less often (adaptive searching).
    ///
    /// Returns how many files the providers were asked about, how many subtitles were
    /// downloaded, and why files were left out, when the providers were the reason.
    pub async fn search_wanted(
        &self,
        ctx: &CommandContext,
        kind: Option<MediaKind>,
    ) -> Result<(usize, usize, Option<&'static str>)> {
        if self.safe_mode() {
            let why = "Safe mode is on, so no subtitle can be written and no provider was asked";
            return Ok((0, 0, Some(why)));
        }
        let settings = self.settings();
        // What no provider has can still be translated from a subtitle that is there.
        let translates = settings.translation.fallback_enabled;
        let infos = || self.switched_on().iter().map(|p| p.info()).collect::<Vec<_>>();
        let mut switched_on = infos();
        if switched_on.is_empty() && !translates {
            return Ok((0, 0, Some("No subtitle provider is switched on")));
        }
        let mut select = wanted::Entity::find().order_by_asc(wanted::Column::MediaFileId);
        if let Some(kind) = kind {
            select = select.filter(wanted::Column::Kind.eq(kind.as_str()));
        }
        let rows = select.all(self.db().conn()).await?;
        let delay = crate::settings::parse_period(&settings.adaptive_searching_delay).unwrap_or(21 * 86_400);
        let delta = crate::settings::parse_period(&settings.adaptive_searching_delta).unwrap_or(7 * 86_400);
        let now = Utc::now();
        let mut files: Vec<WantedFile> = Vec::new();
        for row in rows {
            let waits = settings.adaptive_searching
                && row.first_search_at.is_some_and(|first| now - first > ChronoDuration::seconds(delay))
                && row.last_search_at.is_some_and(|last| now - last < ChronoDuration::seconds(delta));
            let language = Language::from_code2(&row.language).map(|language| SubLang {
                language,
                forced: row.forced,
                hi: row.hi,
            });
            // The rows are in the order of their files, and a large library has hundreds of
            // thousands of them.
            if files.last().is_none_or(|file| file.id != row.media_file_id) {
                files.push(WantedFile {
                    id: row.media_file_id,
                    kind: MediaKind::parse(&row.kind),
                    missing: Vec::new(),
                    due: false,
                });
            }
            if let Some(file) = files.last_mut() {
                file.missing.extend(language);
                file.due |= !waits;
            }
        }
        files.retain(|file| file.due);
        let mut searched = 0;
        let mut downloaded = 0;
        let mut paused: Vec<MediaKind> = Vec::new();
        let mut unasked = false;
        let total = files.len();
        let mut said: Option<Instant> = None;
        for (done, file) in files.into_iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            if said.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
                ctx.progress(format!("Searching for missing subtitles: {done} of {total} media file(s)"))
                    .await;
                said = Some(Instant::now());
                // The search can take hours, and providers may be switched on or off meanwhile.
                switched_on = infos();
            }
            if file.kind.is_some_and(|kind| paused.contains(&kind)) {
                continue;
            }
            // Reading the media file and its folder takes long, and leads to nothing when there
            // is nobody to ask.
            let askable = switched_on.iter().any(|provider| {
                file.kind.is_none_or(|kind| provider.kinds.contains(&kind))
                    && file.missing.iter().any(|language| provider.has(language))
            });
            if !askable && !translates {
                unasked = true;
                continue;
            }
            let Ok(media) = self.media(file.id).await else { continue };
            if (settings.only_monitored && !media.monitored)
                || Self::excluded(&settings, &media)
                || paused.contains(&media.kind)
            {
                continue;
            }
            match guarded(self.search_missing(&media, false)).await {
                Some(Ok((found, reached))) => {
                    downloaded += found.len();
                    match reached {
                        Reached::Asked => searched += 1,
                        // The other files of this kind would find the same providers paused.
                        Reached::AllPaused => paused.push(media.kind),
                        Reached::Nobody => unasked = true,
                        Reached::NothingMissing => {}
                    }
                }
                Some(Err(error)) if error.is_safe_mode() => return Err(error),
                Some(Err(error)) => {
                    searched += 1;
                    tracing::warn!(file = %media.label(), %error, "wanted subtitle search failed");
                }
                None => {
                    searched += 1;
                    tracing::error!(file = %media.label(), "wanted subtitle search stopped unexpectedly");
                }
            }
        }
        let why = if !paused.is_empty() {
            Some("Subtitle providers are paused after errors, so not every file was searched")
        } else if unasked && searched == 0 {
            Some("No available subtitle provider has the missing languages")
        } else {
            None
        };
        Ok((searched, downloaded, why))
    }

    /// Looks for better subtitles than those downloaded lately (Bazarr's upgrade task).
    pub async fn upgrade(&self, ctx: &CommandContext) -> Result<(usize, usize)> {
        let settings = self.settings();
        if !settings.upgrade_subs || self.safe_mode() {
            return Ok((0, 0));
        }
        let since = Utc::now() - ChronoDuration::days(i64::from(settings.days_to_upgrade_subs));
        let actions: &[&str] = if settings.upgrade_manual {
            &["downloaded", "upgraded", "manual", "uploaded", "translated"]
        } else {
            &["downloaded", "upgraded"]
        };
        let rows = history::Entity::find()
            .filter(history::Column::CreatedAt.gte(since))
            .filter(history::Column::Action.is_not_in(SAME_SUBTITLE))
            .order_by_desc(history::Column::CreatedAt)
            .order_by_desc(history::Column::Id)
            .all(self.db().conn())
            .await?;
        // The newest record of a file says whose subtitle it is now. One that was replaced under
        // another name is done with, even when the old file could not be removed.
        let replaced: HashSet<i64> = rows.iter().filter_map(|r| r.upgraded_from).collect();
        let mut seen: HashSet<(i64, String)> = HashSet::new();
        let mut latest: Vec<history::Model> = Vec::new();
        for row in rows {
            let (Some(media), Some(path)) = (row.media_file_id, row.subtitles_path.clone()) else { continue };
            if seen.insert((media, path))
                && actions.contains(&row.action.as_str())
                && !replaced.contains(&row.id)
            {
                latest.push(row);
            }
        }
        let mut tried = 0;
        let mut upgraded = 0;
        let total = latest.len();
        for (done, row) in latest.into_iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            if done % 5 == 0 {
                ctx.progress(format!("Looking for better subtitles: {done} of {total} looked at")).await;
            }
            let (Some(score), Some(out_of)) = (row.score, row.score_out_of) else { continue };
            if score >= out_of - 3 {
                continue;
            }
            let Some(path) = row.subtitles_path.as_deref() else { continue };
            if !self.core().fs().exists(Path::new(path)).await {
                continue;
            }
            let Some(media_file_id) = row.media_file_id else { continue };
            let Ok(media) = self.media(media_file_id).await else { continue };
            let Some(lang) = row.language.as_deref().and_then(SubLang::parse_key) else { continue };
            // What the wanted search leaves alone, an upgrade leaves alone too.
            if (settings.only_monitored && !media.monitored)
                || Self::excluded(&settings, &media)
                || (is_strm(&media) && !settings.enable_strm_support)
            {
                continue;
            }
            // The file may have been changed on the disk since it was last looked at.
            if let Err(error) = self.index_media(&media).await {
                tracing::warn!(file = %media.label(), %error, "subtitles of a media file not indexed");
                continue;
            }
            if !self.is_still(&row).await? {
                continue;
            }
            let (profile, _) = self.profile_of(&media).await?;
            let Some(profile) = profile else { continue };
            // Nothing better is wanted of a language the profile no longer asks for.
            let Some(hi) = upgrade_hi(&profile, lang) else { continue };
            let movie = media.kind == MediaKind::Movie;
            let minimum_percent =
                if movie { settings.minimum_score_movie } else { settings.minimum_score_episode };
            let floor = score.max(score::minimum_points(&settings.scores, movie, minimum_percent));
            let entries = [Entry { language: lang.language.code2, forced: lang.forced, hi }];
            tried += 1;
            let video = Video::from_media(&media, settings.use_scene_name);
            let search = self.search_entries(&media, &video, &profile, &entries, Some((floor, &row)), false);
            match guarded(search).await {
                Some(Ok((done, _))) => upgraded += done.len(),
                Some(Err(error)) if error.is_safe_mode() => return Err(error),
                Some(Err(error)) => {
                    tracing::warn!(file = %media.label(), %error, "subtitle upgrade failed");
                }
                None => tracing::error!(file = %media.label(), "subtitle upgrade stopped unexpectedly"),
            }
        }
        Ok((tried, upgraded))
    }

    // ----- manual search ----------------------------------------------------------------------

    pub async fn manual_search(
        &self,
        media_file_id: i64,
        input: SubtitleSearchInput,
    ) -> Result<SubtitleSearchAnswer> {
        self.prune_kept();
        let media = self.media(media_file_id).await?;
        let settings = self.settings();
        let (profile, _) = self.profile_of(&media).await?;
        let mut languages: Vec<SubLang> =
            input.languages.iter().filter_map(|l| SubLang::parse_key(l)).collect();
        if languages.is_empty() {
            let Some(profile) = &profile else {
                return Err(Error::invalid(
                    "the title has no subtitle profile; name the languages to search for",
                ));
            };
            for item in &profile.items {
                if let Some(language) = Language::from_code2(&item.language) {
                    languages.push(SubLang::new(language, item.forced, item.hi == HiMode::Required));
                }
            }
        }
        // Providers filter forced and hearing-impaired themselves; ask for each language once
        // with each mark that is wanted.
        let mut asked: Vec<SubLang> = Vec::new();
        for l in languages {
            if !asked.contains(&l) {
                asked.push(l);
            }
        }
        let video = Video::from_media(&media, settings.use_scene_name);
        let Answers { found, failures, paused: throttled, .. } =
            self.search_providers(&media, &video, &asked).await?;
        let movie = video.is_movie();
        let without_hash_max = settings.scores.max_score(movie);
        let names: HashMap<&'static str, &'static str> =
            providers::all().iter().map(|p| (p.info().key, p.info().name)).collect();
        let mut results = Vec::new();
        for f in found {
            let wanted_hi = asked.iter().any(|l| l.language.code2 == f.language && l.hi);
            let (score, without_hash, matched, not_matched) = self.score_of(&settings, &video, &f, wanted_hi);
            if !Self::episode_verified(&video, &f, &matched) {
                continue;
            }
            let filtered = profile.as_ref().is_some_and(|p| {
                !profiles::release_allowed(&f.release_info(), &p.must_contain, &p.must_not_contain)
            });
            let token = {
                let mut bytes = [0u8; 12];
                let _ = getrandom::fill(&mut bytes);
                hex::encode(bytes)
            };
            let key = SubLang::parse_key(&f.language)
                .map(|l| SubLang { forced: f.forced, hi: f.hearing_impaired, ..l }.key())
                .unwrap_or(f.language.clone());
            results.push(SubtitleSearchResult {
                token: token.clone(),
                provider: f.provider.clone(),
                provider_name: names
                    .get(f.provider.as_str())
                    .copied()
                    .unwrap_or(f.provider.as_str())
                    .to_string(),
                subtitle_id: f.id.clone(),
                language_name: language_name(&key),
                language: key,
                forced: f.forced,
                hearing_impaired: f.hearing_impaired,
                releases: f.releases.clone(),
                uploader: f.uploader.clone(),
                page_link: f.page_link.clone(),
                score,
                score_percent: if without_hash_max > 0 {
                    (f64::from(without_hash.max(score.min(without_hash_max))) * 10_000.0
                        / f64::from(without_hash_max))
                    .round()
                        / 100.0
                } else {
                    0.0
                },
                matches: matched,
                dont_match: not_matched,
                machine: f.machine,
                filtered,
            });
            self.inner
                .kept
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(token, crate::service::Kept { at: Instant::now(), media_file_id, found: f, score });
        }
        results.sort_by(|a, b| b.score.cmp(&a.score).then(a.provider.cmp(&b.provider)));
        Ok(SubtitleSearchAnswer { results, failures, throttled })
    }

    pub async fn manual_download(
        &self,
        media_file_id: i64,
        input: SubtitleDownloadInput,
    ) -> Result<SubtitleActionResult> {
        let kept = self
            .inner
            .kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&input.token)
            .cloned()
            .ok_or_else(|| Error::invalid("that search result has expired; search again"))?;
        if kept.media_file_id != media_file_id {
            return Err(Error::invalid("that search result is for another media file"));
        }
        let media = self.media(media_file_id).await?;
        self.writable(&media)?;
        let settings = self.settings();
        let video = Video::from_media(&media, settings.use_scene_name);
        let (profile, _) = self.profile_of(&media).await?;
        let original =
            input.original_format.unwrap_or_else(|| profile.as_ref().is_some_and(|p| p.original_format));
        let (_, _, matched, not_matched) =
            self.score_of(&settings, &video, &kept.found, kept.found.hearing_impaired);
        let lang = kept.found.lang().ok_or_else(|| Error::invalid("the subtitle's language is not known"))?;
        let origin = Origin {
            action: HistoryAction::Manual,
            found: Some(kept.found.clone()),
            score: Some(kept.score),
            matched,
            not_matched,
            replaces: None,
            automatic: false,
        };
        let saved = self.fetch_and_save(&media, &video, &kept.found, lang, original, origin).await?;
        let track = self.track_at(media_file_id, &saved.path).await?;
        Ok(SubtitleActionResult { message: saved.message, subtitle: track })
    }

    pub(crate) async fn track_at(&self, media_file_id: i64, path: &Path) -> Result<Option<SubtitleTrack>> {
        let text = path.display().to_string();
        Ok(self
            .tracks_of(media_file_id)
            .await?
            .into_iter()
            .find(|t| t.path.as_deref() == Some(text.as_str())))
    }

    // ----- writing ----------------------------------------------------------------------------

    async fn fetch_and_save(
        &self,
        media: &SubtitleMedia,
        video: &Video,
        found: &Found,
        lang: SubLang,
        original: bool,
        origin: Origin,
    ) -> Result<Saved> {
        let bytes = self.download_found(found).await?;
        self.save_found(media, video, bytes, lang, original, origin).await
    }

    /// Writes what was downloaded for a find, taking the subtitle out of its archive.
    async fn save_found(
        &self,
        media: &SubtitleMedia,
        video: &Video,
        bytes: Vec<u8>,
        lang: SubLang,
        original: bool,
        origin: Origin,
    ) -> Result<Saved> {
        let provider = origin.found.as_ref().map(|f| f.provider.clone()).unwrap_or_default();
        let write = async {
            let content = crate::archive::subtitle_from(bytes, video, lang.forced).map_err(|e| {
                Error::Provider(ProviderError::new(
                    &provider,
                    crate::error::ProviderErrorKind::ParseResponseError,
                    e,
                ))
            })?;
            self.save(media, video, &content, lang, original, None, origin).await
        };
        guarded(write).await.unwrap_or_else(|| {
            Err(Error::internal("the subtitle could not be read or written (internal error)"))
        })
    }

    /// Writes a subtitle beside its media file: decoded, checked, turned into SubRip unless
    /// the original format is kept, modified, encoded, then synced and post-processed as the
    /// settings say, and recorded.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn save(
        &self,
        media: &SubtitleMedia,
        video: &Video,
        content: &[u8],
        lang: SubLang,
        original: bool,
        name_hint: Option<&str>,
        origin: Origin,
    ) -> Result<Saved> {
        self.core().events().allow_change()?;
        let settings = self.settings();
        let (text, label) = encoding::decode(content, Some(&lang.language));
        let fps = video.fps;
        let mut doc = SubDoc::parse(&text, fps)
            .or_else(|| {
                let ext = name_hint.and_then(|n| n.rsplit('.').next()).and_then(SubFormat::from_extension);
                ext.and_then(|_| SubDoc::parse(&text, fps.or(Some(23.976))))
            })
            .ok_or_else(|| {
                Error::invalid("the subtitle could not be read: it is not a known subtitle format")
            })?;
        if doc.events.is_empty() {
            return Err(Error::invalid("the subtitle has no lines"));
        }
        let format = if original { doc.format } else { SubFormat::Srt };
        let mod_list = mods::parse_all(&settings.mods);
        if !mod_list.is_empty() {
            mods::apply(&mut doc, &mod_list, Some(&lang.language));
            if shows_nothing(&doc) {
                return Err(Error::invalid("the modifications leave no line of the subtitle"));
            }
        }
        let rendered = doc.to_string_as(format);
        let bytes = if settings.utf8_encode {
            rendered.clone().into_bytes()
        } else {
            encoding::encode(&rendered, label)
        };
        let old = origin.replaces.as_ref().and_then(|old| old.subtitles_path.as_deref());
        let path = self.place_for(media, &lang, format, old, origin.automatic).await?;
        let fs = self.core().fs();
        // The better subtitle can get another name than the old one, which then goes.
        let mut leftover = None;
        if let Some(old) = &origin.replaces {
            if !self.is_still(old).await? {
                return Err(Error::Conflict("the subtitle to upgrade was replaced in the meantime".into()));
            }
            leftover = old.subtitles_path.as_deref().map(PathBuf::from).filter(|old| *old != path);
            if leftover.is_some() && fs.exists(&path).await {
                return Err(Error::Conflict(format!("{} is another subtitle", path.display())));
            }
        }
        if let Some(dir) = path.parent() {
            fs.create_dir_all(dir).await?;
        }
        fs.write_atomic(&path, &bytes).await?;
        if settings.chmod_enabled
            && let Ok(mode) = u32::from_str_radix(settings.chmod.trim(), 8)
        {
            fs.set_mode(&path, mode).await?;
        }
        let mut written = self.stamp(&path).await;
        let movie = media.kind == MediaKind::Movie;
        let out_of = settings.scores.max_score(movie);
        let percent = origin.score.map(|s| f64::from(s) * 100.0 / f64::from(out_of.max(1)));
        let provider = origin.found.as_ref().map(|f| f.provider.clone());
        let verb = match origin.action {
            HistoryAction::Upgraded => "upgraded",
            HistoryAction::Manual => "manually downloaded",
            HistoryAction::Uploaded => "uploaded",
            HistoryAction::Translated => "translated",
            HistoryAction::Extracted => "extracted",
            _ => "downloaded",
        };
        let mut message = match (&provider, percent) {
            (Some(p), Some(pct)) => {
                format!("{} subtitles {verb} from {p} with a score of {:.2}%.", lang.label(), pct)
            }
            (Some(p), None) => format!("{} subtitles {verb} from {p}.", lang.label()),
            _ => format!("{} subtitles {verb}.", lang.label()),
        };
        // Sync, when the settings ask for it for this subtitle.
        let sync = &settings.sync;
        let under = |use_threshold: bool, threshold: i32| {
            !use_threshold || percent.is_none_or(|p| p < f64::from(threshold))
        };
        if sync.enabled
            && matches!(
                origin.action,
                HistoryAction::Downloaded | HistoryAction::Upgraded | HistoryAction::Manual
            )
            && !provider
                .as_ref()
                .is_some_and(|p| sync.blacklisted_providers.contains(p) || p == "embeddedsubtitles")
            && !sync.blacklisted_languages.iter().any(|l| l == lang.language.code2)
            && if movie {
                under(sync.use_threshold_movie, sync.threshold_movie)
            } else {
                under(sync.use_threshold_episode, sync.threshold_episode)
            }
        {
            match self.sync_path(media, &path, Some(&lang.language), &doc, None, None).await {
                Ok(outcome) => {
                    message.push_str(&format!(" {}", capitalize(&outcome)));
                    written = self.stamp(&path).await;
                }
                Err(error) => tracing::warn!(path = %path.display(), %error, "subtitle not synced"),
            }
        }
        // Syncing takes a while: the user may have put another subtitle there by now.
        if let (Some(replaced), Some(old)) = (&origin.replaces, leftover)
            && matches!(self.is_still(replaced).await, Ok(true))
        {
            match fs.remove_file(&old).await {
                Ok(()) => message.push_str(&format!(
                    " {} was removed.",
                    old.file_name().unwrap_or_default().to_string_lossy()
                )),
                Err(error) => tracing::warn!(path = %old.display(), %error, "replaced subtitle not removed"),
            }
        }
        let record = Record {
            language: Some(lang.key()),
            provider: provider.clone(),
            subtitle_id: origin.found.as_ref().map(|f| f.id.clone()),
            score: origin.score,
            score_out_of: origin.score.map(|_| out_of),
            description: message.clone(),
            subtitles_path: Some(path.display().to_string()),
            matched: origin.matched.clone(),
            not_matched: origin.not_matched.clone(),
            upgraded_from: origin.replaces.as_ref().map(|old| old.id),
        };
        self.record(media, origin.action, record).await?;
        self.index_media(media).await?;
        if let Some(written) = written {
            self.mark_provider_score(media, &path, provider.clone(), origin.score, written).await;
        }
        // Post-processing.
        let pp = &settings.post_processing;
        if pp.enabled
            && !pp.command.trim().is_empty()
            && if movie {
                under(pp.use_threshold_movie, pp.threshold_movie)
            } else {
                under(pp.use_threshold_episode, pp.threshold_episode)
            }
        {
            let vars = PostVars {
                video: media.path.clone(),
                subtitle: path.clone(),
                language: Some(lang),
                audio_language: media.audio_languages.first().and_then(|l| Language::parse(l)),
                score: percent.map(|p| (p * 100.0).round() / 100.0).unwrap_or(0.0),
                subtitle_id: origin.found.as_ref().map(|f| f.id.clone()).unwrap_or_default(),
                provider: provider.clone().unwrap_or_default(),
                uploader: origin.found.as_ref().and_then(|f| f.uploader.clone()).unwrap_or_default(),
                release_info: origin.found.as_ref().map(|f| f.release_info()).unwrap_or_default(),
                title_id: media.title_id,
                media_file_id: media.file_id,
            };
            let before = self.stamp(&path).await;
            match output::post_process(fs, &settings, &vars).await {
                Ok(out) if !out.is_empty() => {
                    tracing::info!(path = %path.display(), "post-processing: {out}")
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(path = %path.display(), %error, "post-processing failed"),
            }
            self.rewritten(&path, before).await;
        }
        self.after_change(media, Some(&path), &lang.key(), origin.action, &message).await;
        Ok(Saved { path, message })
    }

    /// Records the provider and score of a written subtitle on its row, with the file as it was
    /// written; none for one the user brought, which may lie where a provider's was.
    async fn mark_provider_score(
        &self,
        media: &SubtitleMedia,
        path: &Path,
        provider: Option<String>,
        score: Option<i32>,
        written: Stamp,
    ) {
        let marked = written::Entity::update_many()
            .col_expr(written::Column::Provider, Expr::value(provider))
            .col_expr(written::Column::Score, Expr::value(score))
            .col_expr(written::Column::Modified, Expr::value(written.modified))
            .filter(written::Column::MediaFileId.eq(media.file_id))
            .filter(written::Column::Path.eq(path.display().to_string()))
            // Else it was changed since.
            .filter(written::Column::Size.eq(written.size))
            .exec(self.db().conn())
            .await;
        if let Err(error) = marked {
            tracing::warn!(path = %path.display(), %error, "the provider of a subtitle was not noted");
        }
    }

    async fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.core().fs().metadata(path).await.ok().map(|m| Stamp::of(&m))
    }

    /// Notes how a subtitle file is after Mediarr changed it, so that it still counts as the
    /// provider's. A file that was not as its row says was not: its row stays.
    async fn rewritten(&self, path: &Path, before: Option<Stamp>) {
        let (Some(before), Some(now)) = (before, self.stamp(path).await) else { return };
        let noted = async {
            let rows = written::Entity::find()
                .filter(written::Column::Path.eq(path.display().to_string()))
                .all(self.db().conn())
                .await?;
            let ids: Vec<i64> = rows.iter().filter(|row| before.is_of(row)).map(|row| row.id).collect();
            written::Entity::update_many()
                .col_expr(written::Column::Size, Expr::value(now.size))
                .col_expr(written::Column::Modified, Expr::value(now.modified))
                .filter(written::Column::Id.is_in(ids))
                .exec(self.db().conn())
                .await?;
            Ok::<_, Error>(())
        };
        if let Err(error) = noted.await {
            tracing::warn!(path = %path.display(), %error, "a change of a subtitle was not noted");
        }
    }

    /// The newest history record that says whose subtitle lies at a path.
    async fn newest_record(&self, media_file_id: i64, path: &str) -> Result<Option<history::Model>> {
        Ok(history::Entity::find()
            .filter(history::Column::MediaFileId.eq(media_file_id))
            .filter(history::Column::SubtitlesPath.eq(path))
            .filter(history::Column::Action.is_not_in(SAME_SUBTITLE))
            .order_by_desc(history::Column::CreatedAt)
            .order_by_desc(history::Column::Id)
            .one(self.db().conn())
            .await?)
    }

    /// Takes the subtitle files that history records brought from another program name for the
    /// subtitles of those records, as that program did. To be called once, with the records
    /// just written: later a file may have been changed.
    pub async fn adopt_history(&self, records: &[i64]) -> Result<()> {
        let mut indexed = HashSet::new();
        for ids in records.chunks(500) {
            let rows = history::Entity::find()
                .filter(history::Column::Id.is_in(ids.iter().copied()))
                .filter(history::Column::Provider.is_not_null())
                .all(self.db().conn())
                .await?;
            for row in rows {
                let (Some(id), Some(path)) = (row.media_file_id, row.subtitles_path.as_deref()) else {
                    continue;
                };
                if self.newest_record(id, path).await?.is_none_or(|newest| newest.id != row.id) {
                    continue;
                }
                if indexed.insert(id) {
                    let Ok(media) = self.media(id).await else { continue };
                    self.index_media(&media).await?;
                }
                let modified = self.stamp(Path::new(path)).await.map(|stamp| stamp.modified);
                written::Entity::update_many()
                    .col_expr(written::Column::Provider, Expr::value(row.provider.clone()))
                    .col_expr(written::Column::Score, Expr::value(row.score))
                    .col_expr(written::Column::Modified, Expr::value(modified))
                    .filter(written::Column::MediaFileId.eq(id))
                    .filter(written::Column::Path.eq(path))
                    .filter(written::Column::Provider.is_null())
                    .exec(self.db().conn())
                    .await?;
            }
        }
        Ok(())
    }

    /// Whether the file a history record names is the subtitle of that record: nothing else was
    /// put there since, by Mediarr or outside it. The files must have been indexed just now.
    async fn is_still(&self, record: &history::Model) -> Result<bool> {
        let (Some(media_file_id), Some(path)) = (record.media_file_id, record.subtitles_path.as_deref())
        else {
            return Ok(false);
        };
        let newest = self.newest_record(media_file_id, path).await?;
        let Some(newest) = newest else { return Ok(false) };
        let same = newest.id == record.id
            || (newest.provider.is_some()
                && newest.provider == record.provider
                && newest.subtitle_id == record.subtitle_id);
        if !same {
            return Ok(false);
        }
        let row = written::Entity::find()
            .filter(written::Column::MediaFileId.eq(media_file_id))
            .filter(written::Column::Path.eq(path))
            .one(self.db().conn())
            .await?;
        let stamp = self.stamp(Path::new(path)).await;
        Ok(row.is_some_and(|r| {
            r.provider == newest.provider
                && r.score == newest.score
                && stamp.is_some_and(|stamp| stamp.is_of(&r))
        }))
    }

    /// Writes a history record.
    pub(crate) async fn record(
        &self,
        media: &SubtitleMedia,
        action: HistoryAction,
        record: Record,
    ) -> Result<i64> {
        let row = history::ActiveModel {
            action: Set(action.as_str().into()),
            media_file_id: Set(Some(media.file_id)),
            title_id: Set(media.title_id),
            media_type: Set(media.media_type.clone()),
            kind: Set(media.kind.as_str().into()),
            language: Set(record.language),
            provider: Set(record.provider),
            subtitle_id: Set(record.subtitle_id),
            score: Set(record.score),
            score_out_of: Set(record.score_out_of),
            description: Set(record.description),
            subtitles_path: Set(record.subtitles_path),
            video_path: Set(Some(media.path.display().to_string())),
            matched: Set(json!(record.matched)),
            not_matched: Set(json!(record.not_matched)),
            upgraded_from: Set(record.upgraded_from),
            label: Set(media.label()),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.db().conn())
        .await?;
        let view = Self::history_view(row.clone(), false);
        self.publish(HISTORY_RESOURCE, Action::Created, Some(row.id), &view);
        Ok(row.id)
    }

    /// Tells the media servers, the webhook and the notifications about a change.
    async fn after_change(
        &self,
        media: &SubtitleMedia,
        path: Option<&Path>,
        language: &str,
        action: HistoryAction,
        message: &str,
    ) {
        let settings = self.settings();
        if let Err(error) = output::call_webhook(
            self.core().http(),
            &settings,
            &self.secrets(),
            path,
            &media.path,
            language,
            media.kind.as_str(),
            action.webhook(),
        )
        .await
        {
            tracing::warn!(%error, "external webhook not called");
        }
        if settings.refresh_media_servers
            && let Some(servers) = self.core().service::<mediarr_mediaservers::MediaServers>()
            && let Some(folder) = media.path.parent()
        {
            let result = servers.scan_paths(&[folder.display().to_string()]).await;
            for reason in &result.skipped {
                tracing::debug!(%reason, "media server not asked to look at a subtitle");
            }
        }
        let added = matches!(
            action,
            HistoryAction::Downloaded
                | HistoryAction::Upgraded
                | HistoryAction::Manual
                | HistoryAction::Uploaded
        );
        let mark = match media.kind {
            MediaKind::Movie => settings.plex_set_movie_added,
            MediaKind::Episode => settings.plex_set_episode_added,
        };
        if added
            && mark
            && let Some(servers) = self.core().service::<mediarr_mediaservers::MediaServers>()
        {
            let (ids, kind, episode) = match media.kind {
                MediaKind::Movie => (
                    mediarr_mediaservers::service::TitleIds {
                        tmdb: media.tmdb_id.map(|id| id.to_string()),
                        imdb: media.imdb_id.clone(),
                        ..Default::default()
                    },
                    mediarr_mediaservers::model::MediaServerLibraryKind::Movie,
                    None,
                ),
                MediaKind::Episode => (
                    mediarr_mediaservers::service::TitleIds {
                        tmdb: media.series_tmdb_id.map(|id| id.to_string()),
                        tvdb: media.series_tvdb_id.map(|id| id.to_string()),
                        imdb: media.series_imdb_id.clone(),
                        ..Default::default()
                    },
                    mediarr_mediaservers::model::MediaServerLibraryKind::Show,
                    media.season.zip(media.episode),
                ),
            };
            let result = servers.mark_added(&ids, kind, episode).await;
            for reason in &result.skipped {
                tracing::debug!(%reason, "a media server was not told the item was just added");
            }
        }
        let manual = matches!(action, HistoryAction::Manual | HistoryAction::Uploaded);
        let announced = matches!(
            action,
            HistoryAction::Downloaded
                | HistoryAction::Upgraded
                | HistoryAction::Manual
                | HistoryAction::Uploaded
                | HistoryAction::Translated
        );
        if announced && !(manual && settings.dont_notify_manual_actions) {
            self.announce(media, path, language, action, message).await;
        }
    }

    async fn announce(
        &self,
        media: &SubtitleMedia,
        path: Option<&Path>,
        language: &str,
        action: HistoryAction,
        message: &str,
    ) {
        let core = self.core();
        let Ok(detail) = core.library().get_title(media.title_id).await else { return };
        let version = detail.title.versions.iter().find(|v| v.id == media.version_id).cloned();
        let title = mediarr_import::announce::title_info(core, &detail.title, version.as_ref()).await;
        let items = mediarr_import::announce::item_infos(&detail.items, &media.item_ids);
        let lang = SubLang::parse_key(language);
        core.events().announce(mediarr_core::announce::Body::SubtitleDownload {
            title,
            items,
            subtitle: mediarr_core::announce::SubtitleInfo {
                language: lang.map(|l| l.language.name.to_string()).unwrap_or_else(|| language.to_string()),
                language_code: language.to_string(),
                forced: lang.is_some_and(|l| l.forced),
                hearing_impaired: lang.is_some_and(|l| l.hi),
                action: action.as_str().to_string(),
                message: message.to_string(),
                path: path.map(|p| p.display().to_string()),
                video_path: media.path.display().to_string(),
            },
        });
    }

    // ----- changing what is there ---------------------------------------------------------------

    pub async fn upload(
        &self,
        media_file_id: i64,
        input: SubtitleUploadInput,
    ) -> Result<SubtitleActionResult> {
        use base64::Engine;
        let media = self.media(media_file_id).await?;
        let lang = SubLang::parse_key(&input.language)
            .ok_or_else(|| Error::invalid(format!("{} is not a language", input.language)))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(input.content.trim())
            .map_err(|_| Error::invalid("the file is not base64"))?;
        if bytes.len() > 20 * 1024 * 1024 {
            return Err(Error::invalid("a subtitle file is at most 20 MB"));
        }
        let settings = self.settings();
        let video = Video::from_media(&media, settings.use_scene_name);
        let content = crate::archive::subtitle_from(bytes, &video, lang.forced).map_err(Error::Invalid)?;
        let (profile, _) = self.profile_of(&media).await?;
        let original = profile.as_ref().is_some_and(|p| p.original_format);
        let origin = Origin {
            action: HistoryAction::Uploaded,
            found: None,
            score: None,
            matched: Vec::new(),
            not_matched: Vec::new(),
            replaces: None,
            automatic: false,
        };
        let saved =
            self.save(&media, &video, &content, lang, original, Some(&input.file_name), origin).await?;
        Ok(SubtitleActionResult {
            message: saved.message,
            subtitle: self.track_at(media_file_id, &saved.path).await?,
        })
    }

    /// A subtitle row that is a file, with its media file.
    async fn external(&self, id: i64) -> Result<(file::Model, SubtitleMedia, PathBuf)> {
        let (row, _) = self.track(id).await?;
        let path = row
            .path
            .clone()
            .map(PathBuf::from)
            .ok_or_else(|| Error::invalid("that subtitle is a track inside the media file"))?;
        let media = self.media(row.media_file_id).await?;
        Ok((row, media, path))
    }

    pub async fn delete_track(&self, id: i64) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let (row, media, path) = self.external(id).await?;
        self.core().fs().remove_file(&path).await?;
        let key = SubLang::parse_key(&row.language)
            .map(|l| SubLang { forced: row.forced, hi: row.hi, ..l }.key())
            .unwrap_or(row.language.clone());
        let message = format!("{} subtitles deleted from disk.", language_name(&key));
        self.record(
            &media,
            HistoryAction::Deleted,
            Record {
                language: Some(key.clone()),
                provider: row.provider.clone(),
                description: message.clone(),
                subtitles_path: Some(path.display().to_string()),
                ..Record::default()
            },
        )
        .await?;
        self.index_media(&media).await?;
        self.after_change(&media, Some(&path), &key, HistoryAction::Deleted, &message).await;
        Ok(SubtitleActionResult { message, subtitle: None })
    }

    async fn read_doc(
        &self,
        path: &Path,
        lang: Option<&Language>,
        fps: Option<f64>,
    ) -> Result<(SubDoc, &'static str)> {
        let bytes = self.core().fs().read(path).await?;
        let (text, label) = encoding::decode(&bytes, lang);
        let doc =
            SubDoc::parse(&text, fps).ok_or_else(|| Error::invalid("the subtitle file could not be read"))?;
        Ok((doc, label))
    }

    async fn write_doc(&self, path: &Path, doc: &SubDoc, label: &str) -> Result<()> {
        let settings = self.settings();
        let format = SubFormat::from_extension(
            &path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(),
        )
        .unwrap_or(doc.format);
        let text = doc.to_string_as(format);
        let bytes = if settings.utf8_encode { text.into_bytes() } else { encoding::encode(&text, label) };
        let before = self.stamp(path).await;
        self.core().fs().write_atomic(path, &bytes).await?;
        self.rewritten(path, before).await;
        Ok(())
    }

    pub async fn content(&self, id: i64) -> Result<SubtitleContent> {
        let (row, _media, path) = self.external(id).await?;
        let bytes = self.core().fs().read(&path).await?;
        let lang = Language::from_code2(&row.language);
        let (text, label) = encoding::decode(&bytes, lang.as_ref());
        Ok(SubtitleContent {
            path: path.display().to_string(),
            format: path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(),
            encoding: label.to_string(),
            text,
        })
    }

    pub async fn apply_mods(&self, id: i64, input: SubtitleModsInput) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let parsed: Vec<Mod> = input
            .mods
            .iter()
            .map(|m| {
                Mod::parse(m).ok_or_else(|| Error::invalid(format!("{m} is not a subtitle modification")))
            })
            .collect::<Result<_>>()?;
        if parsed.is_empty() {
            return Err(Error::invalid("no modification was named"));
        }
        let (row, media, path) = self.external(id).await?;
        let lang = Language::from_code2(&row.language);
        let (mut doc, label) = self.read_doc(&path, lang.as_ref(), media.fps).await?;
        let before = doc.clone();
        let used = mods::apply(&mut doc, &parsed, lang.as_ref());
        if shows_nothing(&doc) {
            return Err(Error::invalid(
                "the modifications would leave no line, so the subtitle was left as it is",
            ));
        }
        let key = SubLang::parse_key(&row.language)
            .map(|l| SubLang { forced: row.forced, hi: row.hi, ..l }.key())
            .unwrap_or(row.language.clone());
        if doc == before {
            let message = format!("Nothing in the {} subtitles was to be changed.", language_name(&key));
            return Ok(SubtitleActionResult {
                message,
                subtitle: self.track_at(media.file_id, &path).await?,
            });
        }
        self.write_doc(&path, &doc, label).await?;
        let message = format!("{} subtitles modified: {}.", language_name(&key), used.join(", "));
        self.record(
            &media,
            HistoryAction::Modified,
            Record {
                language: Some(key.clone()),
                description: message.clone(),
                subtitles_path: Some(path.display().to_string()),
                ..Record::default()
            },
        )
        .await?;
        self.index_media(&media).await?;
        self.after_change(&media, Some(&path), &key, HistoryAction::Modified, &message).await;
        Ok(SubtitleActionResult { message, subtitle: self.track_at(media.file_id, &path).await? })
    }

    /// Syncs a subtitle file; the aligned subtitle replaces it when the sync is good enough.
    /// `language` is the subtitle's, which its character set is told by. With `record`, the
    /// subtitle's language and marks, the history gets a record of it. Returns what happened.
    async fn sync_path(
        &self,
        media: &SubtitleMedia,
        path: &Path,
        language: Option<&Language>,
        doc: &SubDoc,
        input: Option<&SubtitleSyncInput>,
        record: Option<SubLang>,
    ) -> Result<String> {
        let _slot = self.inner.syncs.take(self.settings().sync.concurrent_syncs).await;
        let mut settings = self.settings();
        if let Some(input) = input {
            if let Some(v) = input.max_offset_seconds {
                settings.sync.max_offset_seconds = v.clamp(1, 3600);
            }
            if let Some(v) = input.no_fix_framerate {
                settings.sync.no_fix_framerate = v;
            }
            if let Some(v) = input.gss {
                settings.sync.gss = v;
            }
        }
        let tools = self.tools().await;
        let probed = self.probe(media).await;
        let streams = probed.as_ref().map(|p| p.subtitles.clone()).unwrap_or_default();
        let reference = match input.and_then(|i| i.reference.as_deref()).filter(|r| !r.trim().is_empty()) {
            Some(text) => crate::sync::Reference::parse(text, &streams)
                .ok_or_else(|| Error::invalid(format!("{text} is not a reference")))?,
            None => {
                let mut ordinal = None;
                if settings.sync.use_original_language || settings.sync.auto_use_original_language {
                    let original = media.original_language.as_deref().and_then(Language::parse);
                    if let (Some(original), Some(found)) = (original, &probed) {
                        ordinal = found
                            .audio
                            .iter()
                            .position(|a| Language::parse(a).is_some_and(|l| l.code3 == original.code3));
                    }
                }
                // An automatic sync with "force audio" always aligns to an audio track: the
                // original language's, or the first.
                if settings.sync.force_audio && input.is_none() && ordinal.is_none() {
                    ordinal = Some(0);
                }
                crate::sync::Reference::Audio(ordinal)
            }
        };
        let scratch = self.core().fs().app_data().join("cache").join("subtitles").join("sync");
        let outcome = crate::sync::run(crate::sync::Job {
            fs: self.core().fs(),
            http: self.core().http(),
            settings: &settings.sync,
            ffmpeg: tools.ffmpeg.as_deref(),
            video: &media.path,
            subtitle: path,
            doc,
            reference,
            scratch: &scratch,
        })
        .await
        .map_err(Error::Unavailable)?;
        if let Some(synced) = &outcome.doc {
            let label = encoding::decode(&self.core().fs().read(path).await?, language).1;
            self.write_doc(path, synced, label).await?;
        }
        if let Some(lang) = record.filter(|_| outcome.accepted) {
            let key = lang.key();
            let message = format!("{} subtitles {}.", language_name(&key), outcome.message);
            self.record(
                media,
                HistoryAction::Synced,
                Record {
                    language: Some(key.clone()),
                    description: message.clone(),
                    subtitles_path: Some(path.display().to_string()),
                    ..Record::default()
                },
            )
            .await?;
            self.after_change(media, Some(path), &key, HistoryAction::Synced, &message).await;
        }
        if outcome.accepted { Ok(outcome.message) } else { Err(Error::Unavailable(outcome.message)) }
    }

    pub async fn sync_track(&self, id: i64, input: SubtitleSyncInput) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let (row, media, path) = self.external(id).await?;
        let lang = Language::from_code2(&row.language);
        let (doc, _) = self.read_doc(&path, lang.as_ref(), media.fps).await?;
        let marked = lang.map(|language| SubLang::new(language, row.forced, row.hi));
        let message = self.sync_path(&media, &path, lang.as_ref(), &doc, Some(&input), marked).await?;
        Ok(SubtitleActionResult {
            message: capitalize(&message),
            subtitle: self.track_at(media.file_id, &path).await?,
        })
    }

    pub async fn translate_track(&self, id: i64, to: &str) -> Result<SubtitleActionResult> {
        self.translate(id, to, false).await
    }

    async fn translate(&self, id: i64, to: &str, automatic: bool) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let (row, media, path) = self.external(id).await?;
        let target =
            SubLang::parse_key(to).ok_or_else(|| Error::invalid(format!("{to} is not a language")))?;
        let from = Language::from_code2(&row.language)
            .ok_or_else(|| Error::invalid("the subtitle's language is not known"))?;
        if from.code2 == target.language.code2 {
            return Err(Error::invalid("the subtitle is already in that language"));
        }
        self.writable(&media)?;
        let (mut doc, _) = self.read_doc(&path, Some(&from), media.fps).await?;
        let settings = self.settings();
        let target_path = self.place_for(&media, &target, SubFormat::Srt, None, automatic).await?;
        let context = crate::translate::Context {
            title: media.label(),
            movie: media.kind == MediaKind::Movie,
            media_file_id: media.file_id,
            source_path: path.display().to_string(),
            target_path: target_path.display().to_string(),
        };
        let name = crate::translate::translate(
            self.core().http(),
            &settings.translation,
            &self.secrets(),
            &mut doc,
            &from,
            &target.language,
            &context,
        )
        .await
        .map_err(Error::Unavailable)?;
        let content = doc.to_string_as(SubFormat::Srt);
        let video = Video::from_media(&media, settings.use_scene_name);
        let movie = media.kind == MediaKind::Movie;
        let out_of = settings.scores.max_score(movie);
        let score = out_of * settings.translation.default_score / 100;
        let origin = Origin {
            action: HistoryAction::Translated,
            found: None,
            score: Some(score),
            matched: Vec::new(),
            not_matched: Vec::new(),
            replaces: None,
            automatic,
        };
        let mut saved = self
            .save(&media, &video, content.as_bytes(), target, false, Some("translated.srt"), origin)
            .await?;
        saved.message = format!("{} subtitles translated to {} with {name}.", from.name, target.label());
        Ok(SubtitleActionResult {
            message: saved.message,
            subtitle: self.track_at(media.file_id, &saved.path).await?,
        })
    }

    /// Takes a text track out of the media file into a subtitle file beside it.
    pub async fn extract_track(&self, id: i64) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let (row, _) = self.track(id).await?;
        let index = row.embedded_track.ok_or_else(|| Error::invalid("that subtitle is already a file"))?;
        let codec = row.codec.clone().unwrap_or_default();
        let media = self.media(row.media_file_id).await?;
        let tools = self.tools().await;
        let ffmpeg = tools.ffmpeg.ok_or_else(|| Error::Unavailable("ffmpeg was not found".into()))?;
        let bytes = embedded::extract(
            self.core().fs(),
            &ffmpeg,
            &media.path,
            index,
            &codec,
            Duration::from_secs(600),
        )
        .await
        .map_err(Error::Unavailable)?;
        let lang = SubLang::parse_key(&row.language)
            .map(|l| SubLang { forced: row.forced, hi: row.hi, ..l })
            .ok_or_else(|| Error::invalid("the track's language is not known"))?;
        let settings = self.settings();
        let video = Video::from_media(&media, settings.use_scene_name);
        let original = matches!(codec.as_str(), "ass" | "ssa");
        let origin = Origin {
            action: HistoryAction::Extracted,
            found: None,
            score: None,
            matched: Vec::new(),
            not_matched: Vec::new(),
            replaces: None,
            automatic: false,
        };
        let saved = self.save(&media, &video, &bytes, lang, original, None, origin).await?;
        Ok(SubtitleActionResult {
            message: saved.message,
            subtitle: self.track_at(media.file_id, &saved.path).await?,
        })
    }

    /// Puts a downloaded subtitle on the blacklist; with `delete_and_search`, deletes its file
    /// and searches for another. A file that is another subtitle by now stays.
    pub async fn blacklist_history(&self, input: SubtitleBlacklistInput) -> Result<SubtitleActionResult> {
        self.core().events().allow_change()?;
        let row = history::Entity::find_by_id(input.history_id)
            .one(self.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("history record {}", input.history_id)))?;
        let (Some(provider), Some(subtitle_id)) = (row.provider.clone(), row.subtitle_id.clone()) else {
            return Err(Error::invalid("that record is not of a subtitle from a provider"));
        };
        let media_file_id =
            row.media_file_id.ok_or_else(|| Error::invalid("the record has no media file"))?;
        let media = self.media(media_file_id).await?;
        // Before the blacklist is written: either all of what was asked for is done or nothing.
        if input.delete_and_search {
            self.core().fs().check(Mutation::RemoveFile, &media.path)?;
        }
        let language = row.language.clone().unwrap_or_default();
        self.add_blacklist(&media, &provider, &subtitle_id, &language).await?;
        let mut message =
            format!("{} subtitles from {provider} are on the blacklist.", language_name(&language));
        if input.delete_and_search {
            // The file may have been changed or renamed on the disk since it was last looked at.
            self.index_media(&media).await?;
            let row = history::Entity::find_by_id(row.id).one(self.db().conn()).await?.unwrap_or(row);
            let mut kept = false;
            if let Some(path) = row.subtitles_path.as_deref().map(Path::new)
                && self.core().fs().exists(path).await
            {
                kept = !self.is_still(&row).await?;
                if kept {
                    message.push_str(" The file there now is not known to be that subtitle and was kept.");
                } else {
                    self.core().fs().remove_file(path).await?;
                }
            }
            self.record(
                &media,
                HistoryAction::Blacklisted,
                Record {
                    language: Some(language.clone()),
                    provider: Some(provider.clone()),
                    subtitle_id: Some(subtitle_id.clone()),
                    description: message.clone(),
                    // With its path the record would count as the newest of a file that stays.
                    subtitles_path: row.subtitles_path.clone().filter(|_| !kept),
                    ..Record::default()
                },
            )
            .await?;
            if kept {
                return Ok(SubtitleActionResult { message, subtitle: None });
            }
            let (found, reached) = self.search_missing(&media, false).await?;
            message.push(' ');
            message.push_str(&if reached == Reached::AllPaused {
                "The providers are paused after errors; a later search looks for another one.".to_string()
            } else if found.is_empty() {
                "No other subtitle was found.".to_string()
            } else {
                found.join(" ")
            });
        }
        Ok(SubtitleActionResult { message, subtitle: None })
    }
}

/// A find for a wanted entry: its score, its score without the hash, the find, and the
/// matches it has and has not.
type Candidate = (i32, i32, Found, Vec<String>, Vec<String>);

fn entry_lang(entry: &Entry, found: &Found) -> SubLang {
    let language = Language::from_code2(entry.language)
        .unwrap_or_else(|| found.lang().map(|l| l.language).unwrap_or(Language::all()[0]));
    SubLang::new(language, entry.forced, found.hearing_impaired && !entry.forced)
}

/// The hearing-impaired rule an upgrade of a subtitle is searched with: that of the profile's
/// item it serves, whatever the subtitle itself is. `None` when the profile does not ask for its
/// language.
fn upgrade_hi(profile: &SubtitleProfile, lang: SubLang) -> Option<HiMode> {
    let modes: Vec<HiMode> = profile
        .items
        .iter()
        .filter(|i| i.language == lang.code() && i.forced == lang.forced)
        .map(|i| i.hi)
        .collect();
    // A profile can ask for both kinds: each subtitle then serves the item of its own.
    let own = if lang.hi { HiMode::Required } else { HiMode::Excluded };
    [own, HiMode::Normal].into_iter().find(|m| modes.contains(m)).or_else(|| modes.first().copied())
}

/// Whether an upgrade may put a find of this language in the place of an old subtitle. Under
/// another name it must not stand beside, or be written over, a second subtitle of its kind, and
/// the profile must be as content with it.
fn can_replace(
    settings: &SubtitleSettings,
    media: &SubtitleMedia,
    profile: &SubtitleProfile,
    tracks: &[file::Model],
    old: &history::Model,
    lang: SubLang,
) -> bool {
    let mut others = tracks.iter().filter(|t| {
        t.path != old.subtitles_path
            && t.language == lang.code()
            && t.forced == lang.forced
            && t.hi == lang.hi
    });
    if old.language.as_deref() != Some(lang.key().as_str()) {
        let content = profile
            .items
            .iter()
            .filter(|i| i.language == lang.code() && i.forced == lang.forced)
            .all(|i| i.hi == HiMode::Normal || lang.hi == (i.hi == HiMode::Required));
        return content && others.next().is_none();
    }
    // In its own format the find's name is only known once it is there.
    let path = output::subtitle_path(&media.path, &lang, SubFormat::Srt, settings).display().to_string();
    !others.any(|t| t.path.is_some() && (profile.original_format || t.path.as_ref() == Some(&path)))
}

/// Whether a document has no line a player would show.
fn shows_nothing(doc: &SubDoc) -> bool {
    doc.events.iter().all(|e| e.comment || e.is_empty())
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether a media file is a `.strm` pointer to a stream.
fn is_strm(media: &SubtitleMedia) -> bool {
    media.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("strm"))
}
