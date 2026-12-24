//! The custom formats a file matches, worked out from what is known of it with the formats as
//! they are now. Upstream does the same each time it needs them
//! (`CustomFormatCalculationService.ParseCustomFormat`), because what was noted at import is
//! out of date as soon as a format changes and was never there for a file brought over from
//! another application.
//!
//! A file has up to three names: that of the release it came from, the one it had before it
//! came into the library, and the one it has there. Each can say something the others do not:
//! the first two what its makers wrote, the last what the naming settings put in, such as what
//! was found in the file. So all of them are looked at.
//!
//! A file that is about to be imported and the same file in the library go through the one
//! function [`FileFormats::matching`], so the two can be compared. Given the name the file will
//! have, importing it does not change what it matches.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};

use mediarr_core::files::MediaFile;
use mediarr_core::media::library::Title;
use mediarr_core::{Core, Error, Result};
use mediarr_indexers::model::IndexerFlag;

use super::matching::{FormatInput, Prepared, indexer_flag_bits};
use super::model::{CustomFormat, indexer_flags};
use crate::decision::settled_languages;
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::parser;
use crate::parser::model::EpisodeReleaseType;
use crate::quality::{self, Quality, StoredQuality};
use crate::service::Releases;

/// What is known of a file, in the library or about to be put there. The quality, languages,
/// release group, edition, size and flags count as they are given; only what they do not cover
/// is read from a name. A file without a known language counts as being in the title's original
/// one, as a release does that names none.
#[derive(Debug, Clone, Copy)]
pub struct KnownFile<'a> {
    /// The name of the release it came from.
    pub scene_name: Option<&'a str>,
    /// Where it was before it was imported, or before it was renamed; none when it was found in
    /// its place.
    pub original_path: Option<&'a str>,
    /// Where it is in the library, or will be once it is imported.
    pub path: &'a str,
    pub quality: Quality,
    pub languages: &'a [Language],
    pub release_group: Option<&'a str>,
    pub edition: Option<&'a str>,
    /// Bytes.
    pub size: i64,
    /// The flags its indexer gave it, by name (see [`flag_bits_by_name`]).
    pub indexer_flags: &'a [String],
    /// What the release it came from holds, when that is known; otherwise the name says it.
    pub release_type: Option<EpisodeReleaseType>,
}

impl<'a> KnownFile<'a> {
    /// The name the file had before, when that is another one.
    fn original_name(&self) -> Option<&'a str> {
        let name = last_part(self.path);
        self.original_path.map(last_part).filter(|n| !n.trim().is_empty() && *n != name)
    }
}

/// The last part of a path of this machine or of another one: a path of a Windows machine has
/// its parts separated by `\`, which elsewhere is a character like any other.
fn last_part(path: &str) -> &str {
    let bytes = path.as_bytes();
    let windows = path.starts_with(r"\\") || (bytes.len() > 1 && bytes[1] == b':') || !path.contains('/');
    path.rsplit(|c| c == '/' || (windows && c == '\\')).next().unwrap_or(path)
}

/// The kind's upstream bits of flags known by name: those an indexer's release has
/// ([`IndexerFlag::name`]) and those upstream uses, for films with or without their `G_`. Names
/// neither has are left out.
pub fn flag_bits_by_name(kind: ReleaseKind, names: &[String]) -> i32 {
    if names.is_empty() {
        return 0;
    }
    let known = indexer_flags(kind);
    names.iter().map(|name| name.trim()).fold(0, |bits, name| {
        let upstream = known.iter().find(|(_, n)| {
            n.eq_ignore_ascii_case(name)
                || (kind == ReleaseKind::Movie
                    && n.strip_prefix("G_").is_some_and(|n| n.eq_ignore_ascii_case(name)))
        });
        bits | match (upstream, IndexerFlag::by_name(name)) {
            (Some((bit, _)), _) => *bit,
            (None, Some(flag)) => indexer_flag_bits(kind, &[flag], None, None),
            (None, None) => 0,
        }
    })
}

/// How many files are remembered at most, of all sets of formats together. Few libraries have
/// that many; the memory is emptied when it is full.
const REMEMBERED_FILES: usize = 200_000;

/// What files matched: by the set of formats and by what is known of the file, the places of
/// the formats in the set.
type Remembered = HashMap<(u64, u64), Box<[usize]>>;

/// Running every pattern of a full set of formats takes about a millisecond for each file, and
/// lists of the library ask for thousands at a time.
static REMEMBERED: LazyLock<Mutex<Remembered>> = LazyLock::new(Mutex::default);

fn remembered() -> MutexGuard<'static, Remembered> {
    REMEMBERED.lock().unwrap_or_else(|e| e.into_inner())
}

fn hash_of(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The custom formats of one media type, ready for looking at many files. Cheap to clone. It
/// holds the formats as they were when it was made, so it is made anew for every piece of work
/// and not kept.
///
/// ```ignore
/// let formats = FileFormats::load(&core, "movie").await?;
/// for file in &files {
///     let ids = formats.ids(file, &title);
/// }
/// ```
///
/// Patterns are compiled once for all files. What a file matched is remembered for as long as
/// neither the formats nor what is known of the file change, so the first look at a file costs
/// up to a millisecond and every later one next to nothing. For more than a few dozen files,
/// do it in `tokio::task::spawn_blocking`.
#[derive(Debug, Clone)]
pub struct FileFormats {
    kind: ReleaseKind,
    /// Ordered by name.
    formats: Arc<Vec<CustomFormat>>,
    /// Tells this set of formats from any other.
    set: u64,
    prepared: Arc<OnceLock<Vec<Prepared>>>,
}

impl FileFormats {
    pub fn new(kind: ReleaseKind, formats: impl IntoIterator<Item = CustomFormat>) -> Self {
        let mut formats: Vec<CustomFormat> = formats.into_iter().collect();
        formats.sort_by(|a, b| a.name.cmp(&b.name));
        let mut hasher = DefaultHasher::new();
        kind.hash(&mut hasher);
        for format in &formats {
            format.id.hash(&mut hasher);
            // Everything a condition says; the numbers in it have no hash of their own.
            format!("{:?}", format.specifications).hash(&mut hasher);
        }
        Self { kind, formats: Arc::new(formats), set: hasher.finish(), prepared: Arc::default() }
    }

    /// The formats a media type has at this moment.
    pub async fn load(core: &Core, media_type: &str) -> Result<Self> {
        let releases = core
            .service::<Releases>()
            .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))?;
        let kind = releases.kind_of(media_type)?;
        Ok(Self::new(kind, releases.custom_formats(media_type).await?))
    }

    /// The formats a file matches, ordered by name. `original_language` and `title_year` are
    /// those of the title it is of.
    pub fn matching(
        &self,
        file: &KnownFile<'_>,
        original_language: Option<Language>,
        title_year: Option<i32>,
    ) -> Vec<&CustomFormat> {
        if self.formats.is_empty() {
            return Vec::new();
        }
        let name = last_part(file.path);
        let original = file.original_name();
        let release = file.scene_name.map(str::trim).filter(|n| !n.is_empty()).or(original).unwrap_or(name);
        let flags = flag_bits_by_name(self.kind, file.indexer_flags);
        // A file counts as being in the languages the release it came from counts as, or that
        // release would look better than the file and be fetched again.
        let languages = settled_languages(file.languages.to_vec(), original_language);
        let names = (release, original, name);
        let known = (names, file.quality.id, &languages, file.release_group, file.edition);
        let key =
            (self.set, hash_of((known, file.size, flags, file.release_type, original_language, title_year)));
        if let Some(found) = remembered().get(&key) {
            return found.iter().filter_map(|place| self.formats.get(*place)).collect();
        }
        let parsed = parser::parse(self.kind, release);
        let mut input =
            FormatInput::from_release(&parsed, file.size, flags, &languages, original_language, title_year)
                .with_filename(name);
        input.original_filename = original.map(str::to_string);
        input.quality = Some(file.quality);
        input.release_group = file.release_group.map(str::to_string);
        input.edition = file.edition.map(str::to_string);
        input.release_type = file.release_type.unwrap_or(input.release_type);
        if self.kind == ReleaseKind::Episode && input.release_type == EpisodeReleaseType::Unknown {
            // The first name need not say which episodes the file holds; another one can.
            let others = [original, Some(name)].into_iter().flatten().filter(|n| *n != release);
            let types = others.filter_map(|n| parser::parse(self.kind, n).episode).map(|e| e.release_type());
            input.release_type =
                types.into_iter().find(|t| *t != EpisodeReleaseType::Unknown).unwrap_or_default();
        }
        let prepared = self.prepared.get_or_init(|| self.formats.iter().map(Prepared::new).collect());
        let found: Box<[usize]> = (self.formats.iter().zip(prepared).enumerate())
            .filter(|(_, (format, prepared))| prepared.matches(format, &input, self.kind))
            .map(|(place, _)| place)
            .collect();
        let formats = found.iter().map(|place| &self.formats[*place]).collect();
        let mut remembered = remembered();
        if remembered.len() >= REMEMBERED_FILES {
            remembered.clear();
        }
        remembered.insert(key, found);
        formats
    }

    /// The formats a file of the library matches, from what is recorded of it, ordered by name.
    /// What was noted of its formats at import is not looked at.
    pub fn of(&self, file: &MediaFile, title: &Title) -> Vec<&CustomFormat> {
        if self.formats.is_empty() {
            return Vec::new();
        }
        let languages: Vec<Language> = file.languages.iter().filter_map(|l| Language::by_name(l)).collect();
        let known = KnownFile {
            scene_name: file.scene_name.as_deref(),
            original_path: file.original_path.as_deref(),
            path: &file.path,
            quality: serde_json::from_value::<StoredQuality>(file.quality.clone())
                .map_or_else(|_| quality::unknown(self.kind), |q| q.resolve(self.kind).quality),
            languages: &languages,
            release_group: file.release_group.as_deref(),
            edition: file.edition.as_deref(),
            size: file.size,
            indexer_flags: &file.indexer_flags,
            release_type: file.release_type.as_deref().and_then(EpisodeReleaseType::by_name),
        };
        self.matching(&known, original_language_of(title), title.year)
    }

    /// The ids of the formats a file of the library matches, as a profile scores them
    /// ([`QualityProfile::format_score`](crate::profiles::QualityProfile::format_score)).
    pub fn ids(&self, file: &MediaFile, title: &Title) -> Vec<i64> {
        self.of(file, title).into_iter().map(|f| f.id).collect()
    }
}

/// The original language of a title, when it is known.
pub fn original_language_of(title: &Title) -> Option<Language> {
    let name = title.data.get("originalLanguage").and_then(serde_json::Value::as_str)?;
    Language::by_name(name.trim())
}
