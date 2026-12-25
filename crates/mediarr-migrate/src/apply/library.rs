//! The library: titles, their versions, their items with what is monitored, and the files on
//! disk, adopted where they are.
//!
//! A title is matched by its id at TMDB (movies), TVDB (series) or MusicBrainz (artists).
//! Each install becomes one version of it, with its own root folder, quality profile and
//! monitored state: two Radarr installs of the same movie give one movie with two versions.
//! The files are recorded as they are on disk; nothing is moved, renamed or downloaded.
//!
//! A later run takes over what was changed at the install since, part by part: a new quality
//! profile does not bring back a tag that was taken off here, nor a newly monitored episode
//! another one. Titles, versions, albums and files that were removed here stay so.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use mediarr_core::files::{MediaFile, MediaFiles, NewMediaFile};
use mediarr_core::media::library::{
    Item, ItemChange, NewItem, NewTitle, NewVersion, Title, TitleChange, TitleDetail, Version, VersionChange,
};
use mediarr_core::media_info::{MediaInfo, SCHEMA_REVISION};
use mediarr_core::{Error, Result};
use mediarr_indexers::model::IndexerFlag;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::indexer_flags;
use mediarr_releases::language::Language;
use mediarr_releases::parser::model::EpisodeReleaseType;
use mediarr_releases::quality::{self, Revision, StoredQuality};
use serde_json::{Map, Value, json};

use super::basics::{real, root_folders_here, tags_for};
use super::connect::availability;
use super::quality::quality_id;
use super::rank;
use super::settings::language_code;
use crate::ctx::{Ctx, PlannedTitle, lacking};
use crate::model::SourceApp;
use crate::print;
use crate::source::SourceData;
use crate::value as v;

/// How many titles go by between two progress messages.
const PROGRESS_EVERY: usize = 25;

/// An item read from the source, with what it is called there and whether it is monitored.
#[derive(Debug, Clone)]
struct Node {
    item: NewItem,
    source: Option<String>,
    monitored: Option<bool>,
    children: Vec<Node>,
    /// Its fingerprint: whether it is monitored, and where it is among the items.
    print: String,
    past: Past,
}

/// What an earlier run says of an item of the install.
#[derive(Debug, Clone, Copy, Default)]
struct Past {
    /// The item of the title it became, while the install has it at the place it had then.
    settled: Option<i64>,
    /// The install says of it what it said then.
    same: bool,
    /// The install says of it what it said then, and what it became is not in the title any more.
    lost: bool,
    /// The install monitors it, or does not, as it did then.
    same_monitored: bool,
    /// The install says something else of it than it did then.
    changed: bool,
}

impl Node {
    fn new_item(&self) -> NewItem {
        let mut item = self.item.clone();
        item.children = self.children.iter().map(Node::new_item).collect();
        item
    }

    /// What the report calls it below `above`.
    fn called(&self, above: Option<&Node>) -> String {
        match (self.item.kind.as_str(), above.and_then(|a| a.item.number), self.item.number) {
            ("episode", Some(season), Some(episode)) => format!("S{season:02}E{episode:02}"),
            _ => self.item.name.clone(),
        }
    }

    fn count(&self) -> usize {
        1 + self.children.iter().map(Node::count).sum::<usize>()
    }
}

fn trimmed(path: &str) -> &str {
    let t = path.trim_end_matches(['/', '\\']);
    if t.is_empty() { path } else { t }
}

/// Whether `path` is `root` or inside it.
pub(super) fn inside(root: &str, path: &str) -> bool {
    let (root, path) = (trimmed(root), trimmed(path));
    path == root || (path.starts_with(root) && path[root.len()..].starts_with(['/', '\\']))
}

/// `path` relative to `folder`, when it is inside it.
fn relative(folder: &str, path: &str) -> Option<String> {
    let folder = trimmed(folder);
    let rest = path.strip_prefix(folder)?;
    let rest = rest.strip_prefix(['/', '\\'])?;
    (!rest.is_empty()).then(|| rest.to_string())
}

/// What a version is called: the media type's usual name for the default install, the
/// install's name for another (`4K`, `Anime`).
pub(super) fn version_name(src: &SourceData, default: &str) -> String {
    if src.instance == crate::model::DEFAULT_INSTANCE {
        return default.to_string();
    }
    let words: Vec<String> = src
        .instance
        .split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.len() <= 3 {
                w.to_ascii_uppercase()
            } else {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect();
    words.join(" ")
}

pub(super) fn int_choice(value: Option<&Value>, choices: &[&'static str]) -> Option<&'static str> {
    match value? {
        Value::String(s) => choices.iter().find(|c| c.eq_ignore_ascii_case(s)).copied(),
        other => choices.get(usize::try_from(v::as_i64(other)?).ok()?).copied(),
    }
}

/// A title's foreign id, the value it is linked under, and all its links.
type Identity = (String, String, Vec<(String, String)>);

/// The title's identifier, the scheme it is linked under and its other links.
fn identity(app: SourceApp, record: &Value) -> Option<Identity> {
    let mut links = Vec::new();
    let positive = |key: &str| v::i(record, key).filter(|i| *i > 0).map(|i| i.to_string());
    match app {
        SourceApp::Radarr => {
            let tmdb = positive("tmdbId")?;
            links.push(("tmdb".to_string(), tmdb.clone()));
            if let Some(imdb) = v::s(record, "imdbId").filter(|s| s.starts_with("tt")) {
                links.push(("imdb".to_string(), imdb));
            }
            Some((format!("tmdb:{tmdb}"), tmdb, links))
        }
        SourceApp::Sonarr => {
            let tvdb = positive("tvdbId")?;
            links.push(("tvdb".to_string(), tvdb.clone()));
            if let Some(imdb) = v::s(record, "imdbId").filter(|s| s.starts_with("tt")) {
                links.push(("imdb".to_string(), imdb));
            }
            if let Some(tmdb) = positive("tmdbId") {
                links.push(("tmdb".to_string(), tmdb));
            }
            if let Some(maze) = positive("tvMazeId") {
                links.push(("tvmaze".to_string(), maze));
            }
            Some((format!("tvdb:{tvdb}"), tvdb, links))
        }
        SourceApp::Lidarr => {
            let mbid = v::s(record, "foreignArtistId").filter(|s| !s.trim().is_empty())?;
            links.push(("musicbrainz".to_string(), mbid.clone()));
            Some((format!("musicbrainz:{mbid}"), mbid, links))
        }
        _ => None,
    }
}

fn scheme_of(app: SourceApp) -> &'static str {
    match app {
        SourceApp::Radarr => "tmdb",
        SourceApp::Sonarr => "tvdb",
        _ => "musicbrainz",
    }
}

/// The language a title was made in, by its name: the interface of an install has that and a
/// number, a database the number alone.
fn original_language(kind: ReleaseKind, record: &Value) -> Option<Value> {
    let said = v::get(record, "originalLanguage")?;
    let numbered = || {
        let id = v::i(said, "id").or_else(|| v::as_i64(said))?;
        Language::from_upstream_id(kind, i32::try_from(id).ok()?)
    };
    let language = v::s(said, "name").and_then(|name| Language::by_name(&name)).or_else(numbered)?;
    let known = ![Language::UNKNOWN, Language::ANY, Language::ORIGINAL].contains(&language);
    known.then(|| json!(language.name()))
}

/// The names a title has besides its own that are listed under `key`, each as `shaped` has it.
fn other_names(record: &Value, key: &str, shaped: impl Fn(&Value) -> Option<Value>) -> Option<Value> {
    let names: Vec<Value> = v::arr(record, key).iter().filter_map(shaped).collect();
    (!names.is_empty()).then_some(Value::Array(names))
}

/// Another name of a movie. One that came from a release or from a person is kept as the
/// library's own; the others are read anew with the movie's information.
fn alternate_title(other: &Value) -> Option<Value> {
    let from = int_choice(v::get(other, "sourceType"), &["tmdb", "mappings", "user", "indexer"]);
    let from = from.filter(|from| ["user", "indexer"].contains(from)).unwrap_or("tmdb");
    Some(json!({ "title": v::s(other, "title")?, "country": null, "language": null, "sourceType": from }))
}

/// The name of a movie in another language.
fn translation(other: &Value) -> Option<Value> {
    let code = language_code(v::get(other, "language")?)?;
    let (language, region) = match code.as_str()?.split_once('-') {
        Some((language, region)) => (language, Some(region)),
        None => (code.as_str()?, None),
    };
    Some(json!({ "language": language, "region": region, "title": v::s(other, "title")? }))
}

/// What tells a release of a title by more than its name, as far as an install knows it.
const NAMES: &[&str] = &["originalLanguage", "originalTitle", "alternateTitles", "translations"];

/// Fills in what of [`NAMES`] a title that is here lacks, when its information was never looked
/// up here, as for one its provider does not list any more. What is looked up has them all.
async fn complete_names(ctx: &Ctx, app: SourceApp, title: &Title, record: &Value) -> Result<()> {
    if title.data.get("lastInfoSync").is_some_and(|at| !at.is_null()) {
        return Ok(());
    }
    let mut data = title.data.clone();
    let Some(known) = data.as_object_mut() else { return Ok(()) };
    let told = title_data(app, record);
    let missing: Vec<(&str, &Value)> = NAMES
        .iter()
        .filter(|key| known.get(**key).is_none_or(Value::is_null))
        .filter_map(|key| Some((*key, told.get(*key)?)))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    known.extend(missing.into_iter().map(|(key, value)| (key.to_string(), value.clone())));
    let change = TitleChange { data: Some(data), ..Default::default() };
    ctx.core.library().update_title(title.id, change).await?;
    Ok(())
}

fn title_data(app: SourceApp, record: &Value) -> Value {
    let mut data = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value.filter(|v| !v.is_null()) {
            data.insert(key.to_string(), value);
        }
    };
    match app {
        SourceApp::Radarr => {
            put("originalLanguage", original_language(ReleaseKind::Movie, record));
            put("originalTitle", v::s(record, "originalTitle").map(Value::String));
            put("alternateTitles", other_names(record, "alternateTitles", alternate_title));
            put("translations", other_names(record, "translations", translation));
            put("studio", v::s(record, "studio").map(Value::String));
            put("runtime", v::i(record, "runtime").filter(|r| *r > 0).map(|r| json!(r)));
            put("certification", v::s(record, "certification").map(Value::String));
            put("inCinemas", v::day(record, "inCinemas").map(Value::String));
            put("digitalRelease", v::day(record, "digitalRelease").map(Value::String));
            put("physicalRelease", v::day(record, "physicalRelease").map(Value::String));
            // A collection none of whose films names it is forgotten.
            let collection = v::get(record, "collection").filter(|c| c.is_object());
            let tmdb =
                collection.and_then(|c| v::i(c, "tmdbId")).or_else(|| v::i(record, "collectionTmdbId"));
            let title = collection
                .and_then(|c| v::s(c, "title").or_else(|| v::s(c, "name")))
                .or_else(|| v::s(record, "collectionTitle"));
            put(
                "collection",
                tmdb.filter(|id| *id > 0)
                    .zip(title)
                    .map(|(id, title)| json!({ "tmdbId": id, "title": title })),
            );
        }
        SourceApp::Sonarr => {
            // Its other names are for single seasons, and are read here with the scene numbering.
            put("originalLanguage", original_language(ReleaseKind::Episode, record));
            put("originalTitle", v::s(record, "originalTitle").map(Value::String));
            put("network", v::s(record, "network").map(Value::String));
            put(
                "status",
                match v::get(record, "status") {
                    Some(Value::Number(n)) if n.as_i64() == Some(-1) => Some(json!("deleted")),
                    other => {
                        int_choice(other, &["continuing", "ended", "upcoming", "deleted"]).map(|s| json!(s))
                    }
                },
            );
            put("firstAired", v::day(record, "firstAired").map(Value::String));
            put("runtime", v::i(record, "runtime").filter(|r| *r > 0).map(|r| json!(r)));
            put(
                "seriesType",
                int_choice(v::get(record, "seriesType"), &["standard", "daily", "anime"]).map(|s| json!(s)),
            );
            put("certification", v::s(record, "certification").map(Value::String));
        }
        _ => {
            let alias = |name: &Value| {
                let name = name.as_str().map(str::trim).filter(|name| !name.is_empty())?;
                Some(json!({ "title": name, "language": null }))
            };
            put("alternateTitles", other_names(record, "aliases", alias));
            put("artistType", v::s(record, "artistType").map(Value::String));
            put("disambiguation", v::s(record, "disambiguation").map(Value::String));
            put("status", int_choice(v::get(record, "status"), &["continuing", "ended"]).map(|s| json!(s)));
        }
    }
    Value::Object(data)
}

fn version_data(app: SourceApp, record: &Value) -> Value {
    match app {
        SourceApp::Radarr => match v::get(record, "minimumAvailability").and_then(availability) {
            Some(a) => json!({ "minimumAvailability": a }),
            None => json!({}),
        },
        SourceApp::Sonarr => {
            let mut data = Map::new();
            if let Some(folder) = v::b(record, "seasonFolder") {
                data.insert("seasonFolder".into(), json!(folder));
            }
            if let Some(new) = int_choice(v::get(record, "monitorNewItems"), &["all", "none"]) {
                data.insert("monitorNewItems".into(), json!(new));
            }
            Value::Object(data)
        }
        _ => match int_choice(v::get(record, "monitorNewItems"), &["all", "none", "new"]) {
            Some(new) => json!({ "monitorNewItems": new }),
            None => json!({}),
        },
    }
}

// ----- items ----------------------------------------------------------------------------------

fn series_nodes(series: &Value, episodes: &[&Value]) -> Vec<Node> {
    let season_monitored: HashMap<i64, bool> = v::arr(series, "seasons")
        .iter()
        .filter_map(|s| Some((v::i(s, "seasonNumber")?, v::flag(s, "monitored"))))
        .collect();
    let mut numbers: Vec<i64> = season_monitored.keys().copied().collect();
    numbers.extend(episodes.iter().filter_map(|e| v::i(e, "seasonNumber")));
    numbers.sort_unstable();
    numbers.dedup();
    let mut seen_place = HashSet::new();
    let mut seen_foreign = HashSet::new();
    numbers
        .into_iter()
        .filter(|n| *n >= 0)
        .map(|number| {
            let mut own: Vec<&&Value> =
                episodes.iter().filter(|e| v::i(e, "seasonNumber") == Some(number)).collect();
            own.sort_by_key(|e| v::i(e, "episodeNumber").unwrap_or(0));
            let children = own
                .into_iter()
                .filter_map(|e| {
                    let episode = v::i(e, "episodeNumber").filter(|n| *n >= 0)?;
                    if !seen_place.insert((number, episode)) {
                        return None;
                    }
                    let foreign = v::i(e, "tvdbId")
                        .filter(|i| *i > 0)
                        .map(|i| format!("tvdb:{i}"))
                        .filter(|f| seen_foreign.insert(f.clone()));
                    let mut data = Map::new();
                    if let Some(day) =
                        v::s(e, "airDate").filter(|d| d.len() >= 10).map(|d| d[..10].to_string())
                    {
                        data.insert("airDate".into(), json!(day));
                    }
                    if let Some(runtime) = v::i(e, "runtime").filter(|r| *r > 0) {
                        data.insert("runtime".into(), json!(runtime));
                    }
                    if let Some(abs) = v::i(e, "absoluteEpisodeNumber").filter(|a| *a > 0) {
                        data.insert("absoluteNumber".into(), json!(abs));
                    }
                    Some(Node {
                        item: NewItem {
                            kind: "episode".into(),
                            number: i32::try_from(episode).ok(),
                            name: v::s(e, "title")
                                .filter(|t| !t.trim().is_empty())
                                .unwrap_or_else(|| "TBA".into()),
                            foreign_id: foreign,
                            data: Value::Object(data),
                            children: Vec::new(),
                        },
                        source: v::i(e, "id").map(|id| format!("episode:{id}")),
                        monitored: v::b(e, "monitored"),
                        children: Vec::new(),
                        print: String::new(),
                        past: Past::default(),
                    })
                })
                .collect();
            Node {
                item: NewItem {
                    kind: "season".into(),
                    number: i32::try_from(number).ok(),
                    name: if number == 0 { "Specials".into() } else { format!("Season {number}") },
                    foreign_id: None,
                    data: json!({}),
                    children: Vec::new(),
                },
                source: v::i(series, "id").map(|id| format!("season:{id}:{number}")),
                monitored: season_monitored.get(&number).copied(),
                children,
                print: String::new(),
                past: Past::default(),
            }
        })
        .collect()
}

fn track_node(track: &Value, seen: &mut HashSet<String>) -> Node {
    let number = v::i32_of(track, "absoluteTrackNumber").filter(|n| *n > 0);
    let duration = v::i(track, "duration").filter(|d| *d > 0).map(|ms| ms / 1000);
    let mut data = Map::new();
    if let Some(medium) = v::i(track, "mediumNumber") {
        data.insert("mediumNumber".into(), json!(medium));
    }
    if let Some(n) = v::get(track, "trackNumber").filter(|n| !n.is_null()) {
        data.insert(
            "trackNumber".into(),
            json!(n.as_str().map(str::to_string).unwrap_or_else(|| n.to_string())),
        );
    }
    if let Some(d) = duration {
        data.insert("duration".into(), json!(d));
    }
    if let Some(number) = number {
        data.insert("absoluteTrackNumber".into(), json!(number));
    }
    if let Some(recording) = v::s(track, "foreignRecordingId") {
        data.insert("recordingId".into(), json!(recording));
    }
    let foreign = v::s(track, "foreignTrackId").filter(|f| !f.is_empty() && seen.insert(f.to_lowercase()));
    if let Some(f) = &foreign {
        data.insert("mbId".into(), json!(f));
    }
    Node {
        item: NewItem {
            kind: "track".into(),
            number,
            name: v::s(track, "title")
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| format!("Track {}", number.unwrap_or(0))),
            foreign_id: foreign,
            data: Value::Object(data),
            children: Vec::new(),
        },
        source: v::i(track, "id").map(|id| format!("track:{id}")),
        monitored: None,
        children: Vec::new(),
        print: String::new(),
        past: Past::default(),
    }
}

fn artist_nodes(albums: &[&Value], tracks: &[&Value]) -> Vec<Node> {
    let mut seen = HashSet::new();
    let mut nodes = Vec::new();
    for album in albums {
        let Some(album_id) = v::i(album, "id") else { continue };
        let Some(album_mbid) = v::s(album, "foreignAlbumId").filter(|f| seen.insert(f.to_lowercase())) else {
            continue;
        };
        let own_tracks: Vec<&&Value> =
            tracks.iter().filter(|t| v::i(t, "albumId") == Some(album_id)).collect();
        let releases = v::arr(album, "releases");
        let chosen = releases
            .iter()
            .find(|r| v::flag(r, "monitored"))
            .or_else(|| releases.first())
            .and_then(|r| v::i(r, "id"));
        let mut release_nodes = Vec::new();
        for release in releases {
            let release_id = v::i(release, "id");
            let Some(mbid) = v::s(release, "foreignReleaseId").filter(|f| seen.insert(f.to_lowercase()))
            else {
                continue;
            };
            let mut of_release: Vec<&&Value> = own_tracks
                .iter()
                .filter(|t| match v::i(t, "albumReleaseId") {
                    Some(r) => Some(r) == release_id,
                    None => release_id == chosen,
                })
                .copied()
                .collect();
            of_release.sort_by_key(|t| v::i(t, "absoluteTrackNumber").unwrap_or(0));
            let countries = match v::get(release, "country") {
                Some(Value::Array(list)) => {
                    list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                }
                Some(Value::String(s)) => s.clone(),
                _ => String::new(),
            };
            let mut data = Map::new();
            if !countries.is_empty() {
                data.insert("country".into(), json!(countries));
            }
            if let Some(format) = v::s(release, "format") {
                data.insert("format".into(), json!(format));
            }
            if let Some(count) = v::i(release, "trackCount") {
                data.insert("trackCount".into(), json!(count));
            }
            if let Some(d) = v::s(release, "disambiguation") {
                data.insert("disambiguation".into(), json!(d));
            }
            if let Some(day) = v::day(release, "releaseDate") {
                data.insert("releaseDate".into(), json!(day));
            }
            release_nodes.push(Node {
                item: NewItem {
                    kind: "release".into(),
                    number: None,
                    name: v::s(release, "title").unwrap_or_else(|| v::text(album, "title")),
                    foreign_id: Some(mbid),
                    data: Value::Object(data),
                    children: Vec::new(),
                },
                source: release_id.map(|id| format!("release:{id}")),
                monitored: Some(
                    v::flag(release, "monitored")
                        || (release_id == chosen && !releases.iter().any(|r| v::flag(r, "monitored"))),
                ),
                children: of_release.into_iter().map(|t| track_node(t, &mut seen)).collect(),
                print: String::new(),
                past: Past::default(),
            });
        }
        let mut data = Map::new();
        if let Some(kind) = v::s(album, "albumType") {
            data.insert("albumType".into(), json!(kind));
        }
        if let Some(day) = v::day(album, "releaseDate") {
            data.insert("releaseDate".into(), json!(day));
        }
        data.insert("anyReleaseOk".into(), json!(v::b(album, "anyReleaseOk").unwrap_or(true)));
        nodes.push(Node {
            item: NewItem {
                kind: "album".into(),
                number: None,
                name: v::text(album, "title"),
                foreign_id: Some(album_mbid),
                data: Value::Object(data),
                children: Vec::new(),
            },
            source: Some(format!("album:{album_id}")),
            monitored: v::b(album, "monitored"),
            children: release_nodes,
            print: String::new(),
            past: Past::default(),
        });
    }
    nodes
}

/// Where the items of a title are, as an earlier run and what happened here since left them.
#[derive(Default)]
struct Order {
    /// The items that are known to be one of the install's.
    claimed: HashSet<i64>,
    /// Whether the items were put into another order here than the install has them in, which
    /// is kept: then new ones are told by their foreign ids alone.
    own: bool,
}

/// Notes in the nodes their fingerprints and what an earlier run says of them. `whole` is for a
/// version that is not here yet, for which everything the install says counts.
fn recall(
    ctx: &Ctx,
    src: &SourceData,
    here: &HashSet<i64>,
    nodes: &mut [Node],
    above: &str,
    whole: bool,
    order: &mut Order,
) {
    for node in nodes {
        let place = print::of(&json!([above, node.item.number, node.item.foreign_id]));
        let monitored = match node.monitored {
            Some(true) => "1",
            Some(false) => "0",
            None => "-",
        };
        node.print = format!("{monitored}.{place}");
        let before = node.source.as_ref().and_then(|source| {
            let (was, at) = ctx.print_before(src, "item", source)?.split_once('.')?;
            Some((
                was == monitored,
                at == place,
                ctx.mapped(src, "item", source).filter(|t| here.contains(t)),
            ))
        });
        if let Some((same_monitored, same_place, item)) = before {
            let same = same_monitored && same_place && !whole;
            node.past = Past {
                settled: item.filter(|_| same_place),
                same,
                lost: same && item.is_none(),
                same_monitored: same_monitored && !whole,
                changed: !same && !whole,
            };
            order.claimed.extend(node.past.settled);
        }
        let name = node.item.foreign_id.clone().or_else(|| node.item.number.map(|n| n.to_string()));
        let below = format!("{above}/{}", name.unwrap_or_default());
        recall(ctx, src, here, &mut node.children, &below, whole, order);
    }
}

/// Whether an item an earlier run knows is somewhere else in the title than at the install.
fn moved_here(items: &HashMap<i64, &Item>, parent: Option<i64>, nodes: &[Node]) -> bool {
    nodes.iter().any(|node| {
        let Some(item) = node.past.settled.and_then(|id| items.get(&id)) else { return false };
        parent.is_some() && item.parent_id != parent
            || node.item.number.is_some() && item.number != node.item.number
            || moved_here(items, Some(item.id), &node.children)
    })
}

/// Takes the nodes for the items with their foreign ids, wherever these are.
fn settle_by_id(ids: &HashMap<(String, String), i64>, nodes: &mut [Node], order: &mut Order) {
    for node in nodes {
        if node.past.settled.is_none()
            && let Some(foreign) = &node.item.foreign_id
            && let Some(id) = ids.get(&(node.item.kind.clone(), foreign.to_lowercase()))
            && order.claimed.insert(*id)
        {
            node.past.settled = Some(*id);
        }
        settle_by_id(ids, &mut node.children, order);
    }
}

/// Holds the items of the install against an earlier run and the `items` of the title.
fn recall_all(ctx: &Ctx, src: &SourceData, items: &[Item], nodes: &mut [Node], whole: bool) -> Order {
    let mut order = Order::default();
    let here: HashSet<i64> = items.iter().map(|i| i.id).collect();
    recall(ctx, src, &here, nodes, "", whole, &mut order);
    let by_id: HashMap<i64, &Item> = items.iter().map(|i| (i.id, i)).collect();
    order.own = moved_here(&by_id, None, nodes);
    if order.own {
        let ids = items
            .iter()
            .filter_map(|i| Some(((i.kind.clone(), i.foreign_id.as_ref()?.to_lowercase()), i.id)))
            .collect();
        settle_by_id(&ids, nodes, &mut order);
    }
    order
}

/// The item of the title the node is, among those below `parent`.
fn matching<'a>(items: &'a [Item], order: &Order, parent: Option<i64>, node: &Node) -> Option<&'a Item> {
    if let Some(id) = node.past.settled {
        return items.iter().find(|i| i.id == id);
    }
    let node = &node.item;
    let below = items
        .iter()
        .filter(|i| i.parent_id == parent && i.kind == node.kind && !order.claimed.contains(&i.id));
    let mut by_number = None;
    for item in below {
        if let (Some(a), Some(b)) = (&item.foreign_id, &node.foreign_id)
            && a.eq_ignore_ascii_case(b)
        {
            return Some(item);
        }
        if by_number.is_none()
            && node.number.is_some()
            && item.number == node.number
            && !(order.own && item.foreign_id.is_some() && node.foreign_id.is_some())
            && (node.kind == "season" || node.kind == "episode" || node.kind == "track")
        {
            by_number = Some(item);
        }
    }
    by_number
}

/// The items of the install held against those of the title.
#[derive(Default)]
struct Sorted {
    /// What the title lacks: the subtrees to add and below what.
    new: Vec<(Option<i64>, Vec<NewItem>)>,
    /// What is among these, by its id at the install.
    made: HashSet<String>,
    merged: usize,
    unchanged: usize,
    /// What the install changed since an earlier run, as the report calls it.
    updated: Vec<String>,
    /// What was removed here and stays so: as the report calls it, and the ids at the install.
    lost: Vec<String>,
    lost_sources: Vec<String>,
}

impl Sorted {
    /// Leaves out a node with all below it.
    fn lose(&mut self, node: &Node) {
        self.lost_sources.extend(node.source.clone());
        for child in &node.children {
            self.lose(child);
        }
    }

    /// What is to be added of a node the title lacks. Something that was removed here is not,
    /// nor what is below it; but a season comes back with the episodes that are new.
    fn added(&mut self, node: &Node, above: Option<&Node>) -> Option<NewItem> {
        if node.past.lost && node.item.kind != "season" {
            self.lost.push(node.called(above));
            self.lose(node);
            return None;
        }
        let children: Vec<NewItem> =
            node.children.iter().filter_map(|child| self.added(child, Some(node))).collect();
        if node.past.lost && children.is_empty() {
            self.lost.push(node.called(above));
            self.lost_sources.extend(node.source.clone());
            return None;
        }
        self.made.extend(node.source.clone());
        let mut item = node.item.clone();
        item.children = children;
        Some(item)
    }

    fn sort(
        &mut self,
        items: &[Item],
        order: &Order,
        parent: Option<i64>,
        nodes: &[Node],
        above: Option<&Node>,
    ) {
        let mut new_here = Vec::new();
        for node in nodes {
            match matching(items, order, parent, node) {
                Some(found) => {
                    if node.past.same {
                        self.unchanged += 1;
                    } else {
                        self.merged += 1;
                    }
                    if node.past.changed {
                        self.updated.push(node.called(above));
                    }
                    self.sort(items, order, Some(found.id), &node.children, Some(node));
                }
                None => new_here.extend(self.added(node, above)),
            }
        }
        if !new_here.is_empty() {
            self.new.push((parent, new_here));
        }
    }

    /// Reports it all but what is new, of which only `moved` items were put in already.
    fn tell(&self, ctx: &mut Ctx, src: &SourceData, title: &str, moved: usize) {
        for _ in 0..self.merged.saturating_sub(moved) {
            ctx.tally.merged(&src.key, "item");
        }
        for name in &self.updated {
            ctx.tally.updated(&src.key, "item", format!("{title}: {name}"));
        }
        for name in &self.lost {
            ctx.tally.left_removed(&src.key, "item", format!("{title}: {name}"));
        }
        let below = self.lost_sources.len().saturating_sub(self.lost.len());
        ctx.tally.left_with_theirs(&src.key, "item", below, self.unchanged);
        for source in &self.lost_sources {
            ctx.set_aside(src, "item", source);
        }
    }
}

/// The items a dry run would have added to a title.
fn plan_items(
    ctx: &mut Ctx,
    items: &mut Vec<Item>,
    title_id: i64,
    parent_id: Option<i64>,
    new: Vec<NewItem>,
) {
    for item in new {
        let id = ctx.placeholder();
        items.push(Item {
            id,
            title_id,
            parent_id,
            kind: item.kind,
            number: item.number,
            name: item.name,
            foreign_id: item.foreign_id,
            data: item.data,
            monitored_in: Vec::new(),
        });
        plan_items(ctx, items, title_id, Some(id), item.children);
    }
}

/// What has to change where the install has an item at another place than the title.
#[derive(Default)]
struct Moves {
    /// Parents the title lacks and something moves below, without their children: below what,
    /// the item, and the id it goes by until it is there.
    parents: Vec<(Option<i64>, NewItem, i64)>,
    changes: Vec<ItemChange>,
}

/// The item of the title with the node's foreign id, wherever it is.
fn known_as(items: &[Item], node: &NewItem) -> Option<usize> {
    let foreign = node.foreign_id.as_deref()?;
    items.iter().position(|i| {
        i.kind == node.kind && i.foreign_id.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(foreign))
    })
}

/// Puts `items` where the install has them: an episode or track known by its foreign id in
/// another season or under another number goes there, so that it is not taken for new, which
/// its id would forbid. Changes `items` and notes in `moves` what is to be stored.
fn follow_moves(
    items: &mut Vec<Item>,
    order: &Order,
    parent: Option<i64>,
    nodes: &[Node],
    moves: &mut Moves,
) {
    for node in nodes {
        // One an earlier run knows at this place of the install stays where it is here.
        let moving = |items: &[Item], child: &Node| {
            known_as(items, &child.item)
                .filter(|_| child.past.settled.is_none())
                .filter(|at| !order.claimed.contains(&items[*at].id))
        };
        let id = match matching(items, order, parent, node) {
            Some(found) => found.id,
            None if node.children.iter().any(|c| moving(items, c).is_some()) => {
                let stand_in = -1 - i64::try_from(moves.parents.len()).unwrap_or(0);
                let mut bare = node.item.clone();
                bare.children = Vec::new();
                items.push(Item {
                    id: stand_in,
                    title_id: 0,
                    parent_id: parent,
                    kind: bare.kind.clone(),
                    number: bare.number,
                    name: bare.name.clone(),
                    foreign_id: bare.foreign_id.clone(),
                    data: bare.data.clone(),
                    monitored_in: Vec::new(),
                });
                moves.parents.push((parent, bare, stand_in));
                stand_in
            }
            None => continue,
        };
        for child in &node.children {
            let Some(at) = moving(items, child) else { continue };
            let item = &mut items[at];
            let number = child.item.number.or(item.number);
            if item.parent_id != Some(id) || item.number != number {
                (item.parent_id, item.number) = (Some(id), number);
                moves.changes.push(ItemChange {
                    id: item.id,
                    parent_id: Some(id),
                    number: Some(number),
                    ..ItemChange::default()
                });
            }
        }
        follow_moves(items, order, Some(id), &node.children, moves);
    }
}

/// Stores what [`follow_moves`] found. What cannot be moved stays where it is, and then shows
/// as an item that could not be added.
async fn store_moves(ctx: &Ctx, title_id: i64, mut moves: Moves) {
    let library = ctx.core.library();
    let mut added: HashMap<i64, i64> = HashMap::new();
    for (parent, item, stand_in) in moves.parents {
        let parent = parent.map(|p| added.get(&p).copied().unwrap_or(p));
        match library.add_items(title_id, parent, vec![item]).await {
            Ok(ids) => added.extend(ids.first().map(|id| (stand_in, *id))),
            Err(e) => tracing::warn!(title_id, "an item could not be added: {e}"),
        }
    }
    for change in &mut moves.changes {
        change.parent_id = change.parent_id.map(|p| added.get(&p).copied().unwrap_or(p));
    }
    moves.changes.retain(|c| c.parent_id.is_none_or(|p| p > 0));
    // All together, as one can take the place another leaves; else whichever can.
    if library.update_items(title_id, &moves.changes).await.is_err() {
        for change in &moves.changes {
            if let Err(e) = library.update_items(title_id, std::slice::from_ref(change)).await {
                tracing::warn!(title_id, "an item could not be moved: {e}");
            }
        }
    }
}

/// Adds items below `parent` and returns how many went in, with why each of the others did
/// not. When they cannot go in together each is added alone, so that one item does not keep
/// its whole season out.
async fn add_missing(
    ctx: &Ctx,
    title_id: i64,
    parent: Option<i64>,
    items: Vec<NewItem>,
) -> (usize, Vec<String>) {
    let library = ctx.core.library();
    let all: usize = items.iter().map(count_items).sum();
    if library.add_items(title_id, parent, items.clone()).await.is_ok() {
        return (all, Vec::new());
    }
    let (mut added, mut failed) = (0, Vec::new());
    let mut queue: VecDeque<(Option<i64>, NewItem)> = items.into_iter().map(|i| (parent, i)).collect();
    while let Some((parent, mut item)) = queue.pop_front() {
        let count = count_items(&item);
        let error = match library.add_items(title_id, parent, vec![item.clone()]).await {
            Ok(_) => {
                added += count;
                continue;
            }
            Err(e) => e,
        };
        let children = std::mem::take(&mut item.children);
        let below = match children.is_empty() {
            true => None,
            false => library.add_items(title_id, parent, vec![item]).await.ok(),
        };
        match below.as_deref().and_then(<[i64]>::first) {
            Some(id) => {
                added += 1;
                queue.extend(children.into_iter().map(|c| (Some(*id), c)));
            }
            None => failed.extend(std::iter::repeat_n(error.to_string(), count)),
        }
    }
    (added, failed)
}

/// The ids the source's items have in the title, with what is monitored and what is not.
#[derive(Default)]
struct Placed {
    /// Each with its id at the install, the one here and its fingerprint.
    ids: Vec<(String, i64, String)>,
    monitored: Vec<i64>,
    unmonitored: Vec<i64>,
    chosen_releases: Vec<i64>,
    /// Albums (whose tracks follow them) monitored or not.
    albums_on: Vec<i64>,
    albums_off: Vec<i64>,
}

impl Placed {
    /// Goes through the items of the install, which are in the title by now. What is monitored
    /// is set for those that were just `made`, or that the install monitors otherwise than it
    /// did. A new track of an album that stays as it is here follows it (`follows`).
    fn place(
        &mut self,
        items: &[Item],
        order: &Order,
        (parent, nodes): (Option<i64>, &[Node]),
        version: i64,
        made: &HashSet<String>,
        follows: Option<bool>,
    ) {
        for node in nodes {
            let Some(found) = matching(items, order, parent, node) else { continue };
            if let Some(source) = &node.source {
                self.ids.push((source.clone(), found.id, node.print.clone()));
            }
            let new = node.source.as_ref().is_some_and(|source| made.contains(source));
            let set = new || !node.past.same_monitored;
            let album = node.item.kind == "album";
            match (node.item.kind.as_str(), node.monitored.filter(|_| set)) {
                ("release", Some(true)) => self.chosen_releases.push(found.id),
                ("release", _) => {}
                ("album", Some(true)) => self.albums_on.push(found.id),
                ("album", Some(false)) => self.albums_off.push(found.id),
                (_, Some(true)) => self.monitored.push(found.id),
                (_, Some(false)) => self.unmonitored.push(found.id),
                (_, None) => match follows.filter(|_| new) {
                    Some(true) => self.monitored.push(found.id),
                    Some(false) => self.unmonitored.push(found.id),
                    None => {}
                },
            }
            let follows = if album { (!set).then(|| found.monitored_in.contains(&version)) } else { follows };
            self.place(items, order, (Some(found.id), &node.children), version, made, follows);
        }
    }
}

// ----- versions --------------------------------------------------------------------------------

/// What the parts of a version's fingerprint are about, as the report names them.
const PARTS: [&str; 5] = ["folder", "monitored", "quality profile", "settings", "tags"];

/// The fingerprint of a version: one of each of [`PARTS`], and whether its folder is in a root
/// folder here. The parts are kept apart so that a later run writes only what was changed.
fn version_print(app: SourceApp, src: &SourceData, record: &Value, path: &str, detached: bool) -> String {
    let parts = [
        json!(path),
        json!(v::b(record, "monitored").unwrap_or(true)),
        json!(v::i(record, "qualityProfileId")),
        version_data(app, record),
        json!(print::tags(src, record)),
    ];
    let mut prints: Vec<String> = parts.iter().map(print::of).collect();
    prints.push(if detached { "0" } else { "1" }.into());
    prints.join(".")
}

/// What stands for `monitored` in the fingerprint of a version whose title the install has no
/// more. It is like nothing an install says, so a title that is there again is taken as it is there.
const GONE: &str = "gone";

/// The fingerprint `before` of a version, once its title is gone from the install.
fn gone_print(before: Option<&str>) -> String {
    let mut parts: Vec<&str> = before.unwrap_or_default().split('.').collect();
    parts.resize(parts.len().max(2), "");
    parts[1] = GONE;
    parts.join(".")
}

/// Whether a version was noted with this fingerprint as one whose title its install has no more.
pub(super) fn is_gone(print: Option<&str>) -> bool {
    print.and_then(|print| print.split('.').nth(1)) == Some(GONE)
}

/// The ids of the titles an install has, when its list was read whole: only such a list tells
/// what is not in it.
fn listed(src: &SourceData) -> Option<HashSet<String>> {
    let whole = !src.problems.iter().any(|(kind, _)| kind == "title");
    whole.then(|| src.list("title").iter().filter_map(v::source_id).collect())
}

/// The versions the other installs of the same application have, each with their instances. An
/// install that has the title no more, as this run or an earlier one saw, is not among them: a
/// title can be given from one to another with its files left where they are.
fn versions_of_others(ctx: &Ctx, src: &SourceData, all: &[&SourceData]) -> HashMap<i64, Vec<String>> {
    let of_app = all.iter().filter(|other| other.app == src.app);
    let lists: HashMap<&str, HashSet<String>> =
        of_app.filter_map(|other| Some((other.instance.as_str(), listed(other)?))).collect();
    ctx.of_other_instances(src, "version", |instance, id, print| {
        !is_gone(print) && lists.get(instance).is_none_or(|ids| ids.contains(id))
    })
}

/// The profile a version has, as it is noted for one that waits for its own.
fn profile_text(version: &Version) -> String {
    version.profile_id.unwrap_or_default().to_string()
}

/// Which parts of a version were changed at its install since `before`.
#[derive(Debug, Clone, Copy)]
struct Changes {
    folder: bool,
    /// The folder is in a root folder here now and was not, or the other way round.
    rooted: bool,
    monitored: bool,
    profile: bool,
    data: bool,
    tags: bool,
}

impl Changes {
    /// All of them when nothing is known from before.
    fn since(before: Option<&str>, now: &str) -> Self {
        let before: Vec<&str> = before.map(|b| b.split('.').collect()).unwrap_or_default();
        let now: Vec<&str> = now.split('.').collect();
        let differs = |part: usize| before.get(part) != now.get(part);
        Self {
            folder: differs(0),
            monitored: differs(1),
            profile: differs(2),
            data: differs(3),
            tags: differs(4),
            rooted: differs(5),
        }
    }

    fn at_install(self) -> [bool; 5] {
        [self.folder, self.monitored, self.profile, self.data, self.tags]
    }

    /// Whether the install changed anything.
    fn any(self) -> bool {
        self.at_install().contains(&true)
    }

    /// What the install changed, as the report names it.
    fn named(self) -> String {
        let parts = PARTS.iter().zip(self.at_install());
        parts.filter(|(_, changed)| *changed).map(|(part, _)| *part).collect::<Vec<_>>().join(", ")
    }
}

// ----- files ----------------------------------------------------------------------------------

fn split_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) => {
            s.split(['/', ',']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
        }
        _ => Vec::new(),
    }
}

/// A run time as seconds, from `01:23:45`, `1:23:45.120` or a number of seconds.
fn seconds(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let mut total = 0.0;
            for part in s.split(':') {
                total = total * 60.0 + part.trim().parse::<f64>().ok()?;
            }
            Some(total)
        }
        _ => None,
    }
}

/// Media info, from the API's summary or the database's full record.
fn media_info(app: Option<SourceApp>, raw: Option<&Value>) -> Option<MediaInfo> {
    let m = raw.filter(|m| m.is_object())?;
    // A database keeps what the program's own analysis read, under other names than its API
    // and with ffprobe's names for the codecs.
    let has = |key: &str| v::get(m, key).is_some();
    if ["videoFormat", "schemaRevision", "containerFormat"].iter().any(|key| has(key))
        || has("audioFormat") && !has("audioCodec")
    {
        return Some(match app {
            Some(SourceApp::Lidarr) => stored_audio(m),
            _ => stored_media(app, m),
        });
    }
    let text = |keys: &[&str]| keys.iter().find_map(|k| v::s(m, k)).filter(|s| !s.is_empty());
    let int = |keys: &[&str]| keys.iter().find_map(|k| v::i(m, k));
    let (mut width, mut height) = (int(&["width"]), int(&["height"]));
    if let Some((w, h)) = v::s(m, "resolution")
        .and_then(|r| r.split_once('x').map(|(w, h)| (w.trim().parse().ok(), h.trim().parse().ok())))
    {
        width = width.or(w);
        height = height.or(h);
    }
    Some(MediaInfo {
        schema_revision: mediarr_core::media_info::SCHEMA_REVISION,
        container: text(&["container"]),
        video_codec: text(&["videoCodec"]),
        video_codec_id: text(&["videoCodecId"]),
        video_profile: text(&["videoProfile"]),
        video_bitrate: int(&["videoBitrate"]),
        video_bit_depth: int(&["videoBitDepth"]).and_then(|d| i32::try_from(d).ok()),
        video_multi_view_count: int(&["videoMultiViewCount"])
            .and_then(|d| i32::try_from(d).ok())
            .unwrap_or(0),
        video_color_primaries: text(&["videoColourPrimaries", "videoColorPrimaries"]),
        video_transfer_characteristics: text(&["videoTransferCharacteristics"]),
        video_dynamic_range: text(&["videoDynamicRange"]),
        video_dynamic_range_type: text(&["videoDynamicRangeType"]),
        width: width.and_then(|w| i32::try_from(w).ok()),
        height: height.and_then(|h| i32::try_from(h).ok()),
        video_fps: v::f(m, "videoFps"),
        scan_type: text(&["scanType"]),
        audio_codec: text(&["audioCodec"]),
        audio_profile: text(&["audioProfile"]),
        audio_bitrate: int(&["audioBitrate", "audioBitRate"]),
        audio_channels: v::f(m, "audioChannels").or_else(|| v::f(m, "audioChannelsContainer")),
        audio_stream_count: int(&["audioStreamCount"]).and_then(|d| i32::try_from(d).ok()).unwrap_or(0),
        audio_sample_rate: int(&["audioSampleRate"]).and_then(|d| i32::try_from(d).ok()),
        audio_bits_per_sample: int(&["audioBitsPerSample", "audioBits"]).and_then(|d| i32::try_from(d).ok()),
        audio_languages: split_list(v::get(m, "audioLanguages")),
        subtitles: split_list(v::get(m, "subtitles")),
        run_time: seconds(v::get(m, "runTime")),
        title: text(&["title"]),
        ..MediaInfo::default()
    })
}

/// The kind of HDR, as Mediarr names it, that Radarr and Sonarr store as a name or a number.
fn hdr_type(app: Option<SourceApp>, stored: &Value) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("pq10", "PQ"),
        ("hdr10", "HDR10"),
        ("hdr10Plus", "HDR10Plus"),
        ("hlg10", "HLG"),
        ("dolbyVision", "DV"),
        ("dolbyVisionHdr10", "DV HDR10"),
        ("dolbyVisionSdr", "DV SDR"),
        ("dolbyVisionHlg", "DV HLG"),
        ("dolbyVisionHdr10Plus", "DV HDR10Plus"),
    ];
    if let Some(name) = stored.as_str() {
        return NAMES.iter().find(|(from, _)| from.eq_ignore_ascii_case(name)).map(|(_, to)| *to);
    }
    // Both start at none; Sonarr has one more before the named kinds, "some HDR".
    let first = if app == Some(SourceApp::Sonarr) { 2 } else { 1 };
    let place = usize::try_from(v::as_i64(stored)?.checked_sub(first)?).ok()?;
    NAMES.get(place).map(|(_, to)| *to)
}

/// Radarr's and Sonarr's stored analysis, put as ffprobe reports a file so that it is named as
/// Mediarr's own analysis names it. It counts as older than that, so the next scan of a file
/// that is here reads it again.
fn stored_media(app: Option<SourceApp>, m: &Value) -> MediaInfo {
    let text = |record: &Value, key: &str| v::s(record, key).filter(|s| !s.is_empty());
    let mut streams = Vec::new();
    let stream = |kind: &str, pairs: Vec<(&str, Option<Value>)>| {
        let mut out = Map::from_iter([("codec_type".to_string(), Value::from(kind))]);
        out.extend(pairs.into_iter().filter_map(|(k, value)| Some((k.to_string(), value?))));
        Value::Object(out)
    };
    let number = |record: &Value, key: &str| v::i(record, key).filter(|n| *n > 0).map(Value::from);
    let string = |record: &Value, key: &str| text(record, key).map(Value::from);
    if text(m, "videoFormat").is_some() {
        streams.push(stream(
            "video",
            vec![
                ("codec_name", string(m, "videoFormat")),
                ("profile", string(m, "videoProfile")),
                ("codec_tag_string", string(m, "videoCodecID")),
                ("width", number(m, "width")),
                ("height", number(m, "height")),
                ("bit_rate", number(m, "videoBitrate")),
                ("bits_per_raw_sample", number(m, "videoBitDepth")),
                ("color_primaries", string(m, "videoColourPrimaries")),
                ("color_transfer", string(m, "videoTransferCharacteristics")),
                ("field_order", text(m, "scanType").map(|s| Value::from(s.to_ascii_lowercase()))),
            ],
        ));
    }
    let audio = |record: &Value, name: [&str; 6]| {
        let [format, codec_id, profile, bitrate, channels, positions] = name;
        let mut profile = text(record, profile).unwrap_or_default();
        // The codec id says Atmos where the profile does not.
        if text(record, codec_id)
            .is_some_and(|id| ["thd+", "ec+3"].iter().any(|atmos| id.eq_ignore_ascii_case(atmos)))
        {
            profile.push_str(" Atmos");
        }
        stream(
            "audio",
            vec![
                ("codec_name", string(record, format)),
                ("profile", Some(profile).filter(|p| !p.is_empty()).map(Value::from)),
                ("bit_rate", number(record, bitrate)),
                ("channels", number(record, channels)),
                ("channel_layout", string(record, positions)),
                ("tags", text(record, "language").map(|l| serde_json::json!({ "language": l }))),
            ],
        )
    };
    // Newer records list the streams; older ones describe the first and count the rest.
    let listed = v::arr(m, "audioStreams");
    if listed.is_empty() {
        if text(m, "audioFormat").is_some() {
            streams.push(audio(
                m,
                [
                    "audioFormat",
                    "audioCodecID",
                    "audioProfile",
                    "audioBitrate",
                    "audioChannels",
                    "audioChannelPositions",
                ],
            ));
        }
    } else {
        streams.extend(
            listed.iter().map(|s| {
                audio(s, ["format", "codecId", "profile", "bitrate", "channels", "channelPositions"])
            }),
        );
    }
    streams.extend(v::arr(m, "subtitleStreams").iter().map(|s| {
        stream("subtitle", vec![("tags", text(s, "language").map(|l| serde_json::json!({ "language": l })))])
    }));
    let probe = serde_json::json!({
        "streams": streams,
        "format": { "format_name": text(m, "containerFormat") },
    });
    let mut info = mediarr_core::media_info::from_probe(&probe);
    info.schema_revision = 0;
    info.run_time = seconds(v::get(m, "runTime"));
    info.video_fps = v::f(m, "videoFps").filter(|fps| *fps > 0.0);
    info.video_multi_view_count = v::i32_of(m, "videoMultiViewCount").unwrap_or(info.video_multi_view_count);
    let hdr = v::get(m, "videoHdrFormat");
    let kind = hdr.and_then(|h| hdr_type(app, h));
    let some_hdr = kind.is_some()
        || app == Some(SourceApp::Sonarr)
            && hdr.is_some_and(|h| {
                v::as_i64(h) == Some(1) || h.as_str().is_some_and(|h| h.eq_ignore_ascii_case("unknownHdr"))
            });
    info.video_dynamic_range = some_hdr.then(|| "HDR".to_string());
    info.video_dynamic_range_type = kind.map(str::to_string);
    if listed.is_empty() {
        info.audio_stream_count = v::i32_of(m, "audioStreamCount").unwrap_or(info.audio_stream_count);
        if info.audio_languages.is_empty() {
            info.audio_languages = split_list(v::get(m, "audioLanguages"));
        }
    }
    if info.subtitles.is_empty() {
        info.subtitles = split_list(v::get(m, "subtitles"));
    }
    info
}

/// The codec Lidarr's tag reader describes (`MPEG Version 1 Audio, Layer 3`), as Mediarr's
/// names it.
fn audio_codec_name(described: &str) -> String {
    let text = described.to_ascii_lowercase();
    // In this order: the description of an Apple Lossless file names MPEG-4 too.
    let known = [
        ("layer 3", "MP3"),
        ("mp3", "MP3"),
        ("layer 2", "MP2"),
        ("layer 1", "MP1"),
        ("flac", "FLAC"),
        ("alac", "ALAC"),
        ("mpeg-4", "AAC"),
        ("mp4a", "AAC"),
        ("aac", "AAC"),
        ("opus", "Opus Version 1 Audio"),
        ("vorbis", "OGG"),
        ("wavpack", "WavPack"),
        ("monkey", "monkey's audio"),
        ("wma", "WMA"),
        ("windows media", "WMA"),
        ("pcm", "PCM"),
    ];
    known
        .iter()
        .find(|(word, _)| text.contains(word))
        .map_or_else(|| described.to_string(), |(_, name)| (*name).to_string())
}

/// Lidarr's stored record of a track's file.
fn stored_audio(m: &Value) -> MediaInfo {
    let int = |key: &str| v::i(m, key).filter(|n| *n > 0);
    let codec = v::s(m, "audioFormat").filter(|s| !s.is_empty()).map(|s| audio_codec_name(&s));
    MediaInfo {
        audio_format: codec.clone(),
        audio_codec: codec,
        // Lidarr counts kilobits.
        audio_bitrate: int("audioBitrate").map(|kbps| kbps * 1000),
        audio_channels: v::f(m, "audioChannels").filter(|c| *c > 0.0),
        audio_stream_count: 1,
        audio_sample_rate: int("audioSampleRate").and_then(|n| i32::try_from(n).ok()),
        audio_bits_per_sample: int("audioBits").and_then(|n| i32::try_from(n).ok()),
        ..MediaInfo::default()
    }
}

/// The names of the languages of a record: `[{ id, name }]` from the API, `[1, 2]` from the
/// database, where each application has numbers of its own.
pub(super) fn languages(kind: ReleaseKind, record: &Value) -> Vec<String> {
    let named = |id: i64| {
        let language = Language::from_upstream_id(kind, i32::try_from(id).ok()?)?;
        Some(language.name().to_string())
    };
    v::arr(record, "languages")
        .iter()
        .filter_map(|l| match l {
            Value::Object(_) => v::s(l, "name").or_else(|| named(v::i(l, "id")?)),
            other => named(v::as_i64(other)?),
        })
        .collect()
}

/// The flags its indexer gave the release of a file, by name; `None` when the install does not
/// say. Those Mediarr's own indexers know have the names Mediarr gives them, the others those
/// custom formats use.
fn flags(kind: ReleaseKind, record: &Value) -> Option<Vec<String>> {
    let bits = v::i(record, "indexerFlags")?;
    let named = indexer_flags(kind).into_iter().filter(|(bit, _)| bits & i64::from(*bit) != 0);
    Some(
        named
            .map(|(_, name)| {
                let plain = name.strip_prefix("G_").unwrap_or(name);
                IndexerFlag::by_name(plain).map_or(plain, |flag| flag.name()).to_string()
            })
            .collect(),
    )
}

/// Whether a file was released as one episode, several or a season; `None` when the install does
/// not know. Its interface names what its database has a number for.
fn release_type(file: &Value) -> Option<String> {
    let known = ["unknown", "singleEpisode", "multiEpisode", "seasonPack", "multiSeasonPack"];
    let named = int_choice(v::get(file, "releaseType"), &known)?;
    EpisodeReleaseType::by_name(named).map(|found| found.as_str().to_string())
}

/// A file that is here already with the type of its release, when that is not known here yet but
/// at the install: custom formats that ask for it would take the file for one that lacks them.
fn with_release_type(here: &MediaFile, file: &Value) -> Option<NewMediaFile> {
    let known = here.release_type.as_deref().and_then(EpisodeReleaseType::by_name);
    let found = release_type(file).filter(|_| known.is_none())?;
    Some(NewMediaFile { release_type: Some(found), ..MediaFiles::as_new(here) })
}

/// The quality of a file as Mediarr stores it, with its name.
fn file_quality(kind: ReleaseKind, record: &Value) -> (Value, String) {
    let id = quality_id(record).unwrap_or(0);
    let rev = v::at(record, &["quality", "revision"]).cloned().unwrap_or(Value::Null);
    let revision = Revision {
        version: v::i32_of(&rev, "version").unwrap_or(1),
        real: v::i32_of(&rev, "real").unwrap_or(0),
        is_repack: v::flag(&rev, "isRepack"),
    };
    let name = quality::find(kind, id)
        .map(|q| q.name.to_string())
        .or_else(|| {
            v::at(record, &["quality", "quality", "name"]).and_then(|n| n.as_str().map(str::to_string))
        })
        .unwrap_or_else(|| "Unknown".into());
    let stored = StoredQuality { quality: id, revision };
    (serde_json::to_value(stored).unwrap_or(Value::Null), name)
}

// ----- the step --------------------------------------------------------------------------------

/// What one source's library step works from.
struct Library<'a> {
    app: SourceApp,
    media_type: &'static str,
    kind: ReleaseKind,
    default_version: String,
    roots: Vec<(String, i64)>,
    /// Where each root folder leads to, with its name, the innermost first.
    real_roots: Vec<(PathBuf, String)>,
    children: HashMap<i64, Vec<&'a Value>>,
    tracks: HashMap<i64, Vec<&'a Value>>,
    files: HashMap<i64, Vec<&'a Value>>,
    /// The source items each file holds, by file id.
    file_items: HashMap<i64, Vec<String>>,
    /// The files of the library this install brought, each with the ids it had there.
    brought: HashMap<i64, Vec<String>>,
    by_link: HashMap<String, i64>,
    /// Of the files looked for below each root folder, how many are not there and how many
    /// there are.
    absent: BTreeMap<String, (usize, usize)>,
    /// The folders of titles that no root folder here contains, by the folder they are in.
    detached: BTreeMap<String, usize>,
    /// The versions other installs of the same application became, with their instances.
    others: HashMap<i64, Vec<String>>,
    /// How many titles were left out because another install has their folder, by the folder
    /// they are in and that install.
    taken: BTreeMap<(String, String), usize>,
}

impl Library<'_> {
    /// The other install of the same application a version is of. When it is of this one too
    /// (`own`), only an install that goes before this one counts.
    fn goes_before(&self, src: &SourceData, version: i64, own: bool) -> Option<String> {
        let others = self.others.get(&version)?.iter();
        others
            .filter(|i| !own || rank(self.app, i) < rank(self.app, &src.instance))
            .min_by_key(|i| rank(self.app, i))
            .cloned()
    }
}

fn parent_of(record: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| v::i(record, k)).filter(|i| *i > 0)
}

/// Brings over the titles of an install. `all` are the installs of the run.
pub async fn library(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    let Some(app) = src.app.filter(|a| a.media_type().is_some()) else { return Ok(()) };
    let media_type = app.media_type().unwrap_or_default();
    let titles = src.list("title");
    ctx.tally.found(&src.key, "title", titles.len());
    if titles.is_empty() {
        return Ok(());
    }
    let Some(descriptor) = ctx.core.library().registry().get(media_type).cloned() else {
        for t in titles {
            ctx.tally.skipped(
                &src.key,
                "title",
                v::name_of(t),
                format!("the {media_type} media type is not enabled"),
            );
        }
        return Ok(());
    };
    let kind = match app {
        SourceApp::Radarr => ReleaseKind::Movie,
        SourceApp::Sonarr => ReleaseKind::Episode,
        _ => ReleaseKind::Music,
    };
    let mut roots: Vec<(String, i64)> = root_folders_here(ctx)
        .await?
        .into_iter()
        .filter(|r| r.media_type == media_type)
        .map(|r| (r.path, r.id))
        .collect();
    // The longest root first, so that a title goes to the innermost one.
    roots.sort_by_key(|(p, _)| std::cmp::Reverse(trimmed(p).len()));
    let mut real_roots = Vec::new();
    for (root, _) in &roots {
        if Path::new(root).is_absolute() {
            real_roots.push((ctx.core.fs().real_path(Path::new(root)).await, root.clone()));
        }
    }
    real_roots.sort_by_key(|(real, _)| std::cmp::Reverse(real.components().count()));

    let mut children: HashMap<i64, Vec<&Value>> = HashMap::new();
    let mut tracks: HashMap<i64, Vec<&Value>> = HashMap::new();
    let mut files: HashMap<i64, Vec<&Value>> = HashMap::new();
    let mut file_items: HashMap<i64, Vec<String>> = HashMap::new();
    match app {
        SourceApp::Sonarr => {
            for e in src.list("episode") {
                if let Some(series) = parent_of(e, &["seriesId"]) {
                    children.entry(series).or_default().push(e);
                }
                if let (Some(file), Some(id)) = (parent_of(e, &["episodeFileId"]), v::i(e, "id")) {
                    file_items.entry(file).or_default().push(format!("episode:{id}"));
                }
            }
        }
        SourceApp::Lidarr => {
            for a in src.list("album") {
                if let Some(artist) = parent_of(a, &["artistId"]) {
                    children.entry(artist).or_default().push(a);
                }
            }
            for t in src.list("track") {
                if let Some(artist) = parent_of(t, &["artistId"]) {
                    tracks.entry(artist).or_default().push(t);
                }
                if let (Some(file), Some(id)) = (parent_of(t, &["trackFileId"]), v::i(t, "id")) {
                    file_items.entry(file).or_default().push(format!("track:{id}"));
                }
            }
        }
        _ => {}
    }
    let album_artist: HashMap<i64, i64> = src
        .list("album")
        .iter()
        .filter_map(|a| Some((v::i(a, "id")?, parent_of(a, &["artistId"])?)))
        .collect();
    let track_artist: HashMap<i64, i64> = src
        .list("track")
        .iter()
        .filter_map(|t| Some((parent_of(t, &["trackFileId"])?, parent_of(t, &["artistId"])?)))
        .collect();
    for f in src.list("mediaFile") {
        let owner = match app {
            SourceApp::Radarr => parent_of(f, &["movieId"]),
            SourceApp::Sonarr => parent_of(f, &["seriesId"]),
            _ => parent_of(f, &["artistId"])
                .or_else(|| v::i(f, "id").and_then(|id| track_artist.get(&id).copied()))
                .or_else(|| parent_of(f, &["albumId"]).and_then(|a| album_artist.get(&a).copied())),
        };
        if let Some(owner) = owner {
            files.entry(owner).or_default().push(f);
        }
    }
    let mut by_link = ctx.core.library().links_of(media_type, scheme_of(app)).await?;
    // With the titles a dry run would have added.
    by_link.extend(
        ctx.planned_titles
            .iter()
            .filter(|((of, _), _)| of == media_type)
            .map(|((_, link), title)| (link.clone(), title.id)),
    );
    let mut brought: HashMap<i64, Vec<String>> = HashMap::new();
    for (source, id) in ctx.mapped_all(src, "mediaFile") {
        brought.entry(id).or_default().push(source);
    }
    let mut lib = Library {
        app,
        media_type,
        kind,
        default_version: descriptor.default_version_name.clone(),
        roots,
        real_roots,
        children,
        tracks,
        files,
        file_items,
        brought,
        by_link: by_link.into_iter().map(|(k, id)| (k.to_lowercase(), id)).collect(),
        absent: Default::default(),
        detached: Default::default(),
        others: versions_of_others(ctx, src, all),
        taken: Default::default(),
    };
    let total = titles.len() as u64;
    for (n, record) in titles.iter().enumerate() {
        if n % PROGRESS_EVERY == 0 {
            ctx.progress("importing", &src.key, "title", n as u64, total);
        }
        let name = v::s(record, "title")
            .or_else(|| v::s(record, "artistName"))
            .unwrap_or_else(|| v::name_of(record));
        if let Err(e) = title(ctx, src, &mut lib, record, &name).await {
            ctx.tally.failed(&src.key, "title", &name, e.to_string());
        }
    }
    ctx.progress("importing", &src.key, "title", total, total);
    for (parent, count) in std::mem::take(&mut lib.detached) {
        ctx.tally.unmapped(
            &src.key,
            "library",
            parent.clone(),
            Some(format!("{count} titles")),
            format!(
                "{parent} is not a root folder on this machine: these titles were imported without a root folder, \
                 with their files as {} knew them. Add {parent} as a root folder once it is reachable here, or map it \
                 to a folder of this machine on the migration page, and they are attached to it.",
                src.key
            ),
        );
    }
    for (root, (absent, all)) in std::mem::take(&mut lib.absent) {
        if absent * 2 > all {
            ctx.tally.unmapped(
                &src.key,
                "library",
                root.clone(),
                Some(format!("{absent} of {all} files are not there")),
                format!(
                    "most of what {} lists below {root} is not on this machine: see that the disk is mounted and \
                     the folder mapping leads to the right level, then import again",
                    src.key
                ),
            );
        }
    }
    for ((parent, other), count) in std::mem::take(&mut lib.taken) {
        let me = &src.key;
        let advice = if all.iter().any(|s| s.key == other) {
            format!(
                "When {parent} is another folder at {me} than at {other}, import {me} in a run of its own, with its \
                 own folder mapping for it. That also puts right the titles only {me} has there."
            )
        } else {
            // Of an earlier run, so this can be that install under another name.
            format!(
                "They are there from an earlier import of {other}. When {me} is that same install, import it under \
                 the name it had then, {other}. When it is another one that keeps its titles in another folder, \
                 import it in a run of its own, with a folder mapping to where that folder is on this machine."
            )
        };
        ctx.tally.unmapped(
            me,
            "library",
            parent.clone(),
            Some(format!("{count} titles")),
            format!(
                "{other} has the same titles in {parent}, and what is in one folder is one version of a title: these \
                 titles were left out. {advice}"
            ),
        );
    }
    ctx.flush().await
}

/// The root folder a path is in, and the folder to give the version.
fn root_for(lib: &Library<'_>, path: &str) -> Option<(i64, String)> {
    let (root, id) =
        lib.roots.iter().find(|(root, _)| inside(root, path) && trimmed(root) != trimmed(path))?;
    let rest = relative(root, path)?;
    Some((*id, rest))
}

/// The folder a title's folder is in.
fn parent_folder(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit_once(['/', '\\'])
        .map(|(parent, _)| if parent.is_empty() { "/".to_string() } else { parent.to_string() })
        .unwrap_or_else(|| path.to_string())
}

/// The other install of the same application that has the folder of a title, by its instance:
/// its files are the version of that install. Of two installs that have become the same
/// version, it is the one that goes first.
fn taken_by(
    ctx: &Ctx,
    src: &SourceData,
    lib: &Library<'_>,
    versions: &[Version],
    own: Option<i64>,
    path: &str,
) -> Option<String> {
    if let Some(instance) = ctx.folders.get(&(lib.app, trimmed(path).to_string()))
        && *instance != src.instance
    {
        return Some(instance.clone());
    }
    versions
        .iter()
        .filter(|v| trimmed(&v.path) == trimmed(path))
        .find_map(|v| lib.goes_before(src, v.id, own == Some(v.id)))
}

/// Stops monitoring what an install brought and has no more: its files went with it, so it would
/// be missing here and downloaded again. The title stays, and so does what was changed here since.
/// What another install has now stays as that one says, so this comes once the titles of all
/// installs were gone through. `known` are the versions the install had brought before this run,
/// by its ids of the titles.
pub async fn titles_gone_there(
    ctx: &mut Ctx,
    src: &SourceData,
    all: &[&SourceData],
    known: HashMap<String, i64>,
) -> Result<()> {
    let Some(listed) = listed(src) else { return Ok(()) };
    let (there, mut gone): (Vec<_>, Vec<_>) = known.into_iter().partition(|(id, _)| listed.contains(id));
    // A title that was removed and added again is there under another id.
    let again: HashSet<i64> = listed.iter().filter_map(|id| ctx.mapped(src, "version", id)).collect();
    gone.retain(|(id, version)| !is_gone(ctx.print_before(src, "version", id)) && !again.contains(version));
    gone.sort_by_key(|(_, version)| *version);
    let others = versions_of_others(ctx, src, all);
    let (given, gone): (Vec<_>, Vec<_>) =
        gone.into_iter().partition(|(_, version)| others.contains_key(version));
    for (id, version) in given {
        let Some(title) = ctx.mapped(src, "title", &id) else { continue };
        let name = match ctx.core.library().get_title(title).await {
            Ok(detail) => detail.title.name,
            Err(Error::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        let app = src.app.unwrap_or(SourceApp::Radarr);
        let now: Vec<String> =
            others[&version].iter().map(|instance| crate::source::key_of(app, instance)).collect();
        ctx.tally.updated(&src.key, "title", format!("{name} (given to {})", now.join(", ")));
        // Nothing of what it said counts any more, should the title come back to it.
        ctx.remember_quietly(src, "version", &id, version, &gone_print(None)).await?;
    }
    // Another library under the name of this install does not say that its titles were removed.
    if gone.len() > there.len() {
        ctx.tally.unmapped(
            &src.key,
            "library",
            "titles",
            Some(format!("{} titles", gone.len())),
            format!(
                "{} does not have most of the titles any more that were imported from it, so they were left as they \
                 are: remove or stop monitoring here what you do not want",
                src.key
            ),
        );
        return Ok(());
    }
    for (id, version) in gone {
        let Some(title) = ctx.mapped(src, "title", &id) else { continue };
        let detail = match ctx.core.library().get_title(title).await {
            Ok(detail) => detail,
            Err(Error::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        let Some(version) = detail.title.versions.iter().find(|v| v.id == version) else { continue };
        let name = &detail.title.name;
        let before = ctx.print_before(src, "version", &id).map(str::to_string);
        let as_brought = before.as_deref().is_some_and(|before| {
            let is = |part: usize, now: Value| before.split('.').nth(part) == Some(print::of(&now).as_str());
            let folder = trimmed(&version.path);
            is(1, json!(true)) && (is(0, json!(folder)) || is(0, json!(format!("{folder}/"))))
        });
        if version.monitored && !as_brought && !ctx.overwrite {
            let why = if before.is_some() {
                "It was changed in Mediarr since it was imported"
            } else {
                "It was imported by an older version of Mediarr, which did not note whether it was changed here since"
            };
            ctx.tally.unmapped(
                &src.key,
                "library",
                name.clone(),
                None,
                format!(
                    "{} does not have this title any more. {why}, so it is still monitored here: remove it or \
                     stop monitoring it when you do not want it",
                    src.key
                ),
            );
            continue;
        }
        if version.monitored && !ctx.dry_run {
            let change = VersionChange { monitored: Some(false), ..Default::default() };
            if let Err(e) = ctx.core.library().update_version(version.id, change).await {
                ctx.tally.failed(&src.key, "title", name, e.to_string());
                continue;
            }
        }
        let now = if version.monitored { "removed there, not monitored any more" } else { "removed there" };
        ctx.tally.updated(&src.key, "title", format!("{name} ({now})"));
        let gone = gone_print(before.as_deref());
        // Should it come back, it still waits for its quality profile.
        let gone = match ctx.lacks(src, "version", &id) {
            Some(stand_in) => lacking(&gone, stand_in),
            None => gone,
        };
        ctx.remember_quietly(src, "version", &id, version.id, &gone).await?;
    }
    Ok(())
}

async fn title(
    ctx: &mut Ctx,
    src: &SourceData,
    lib: &mut Library<'_>,
    record: &Value,
    name: &str,
) -> Result<()> {
    let Some(source_id) = v::source_id(record) else { return Ok(()) };
    let Some((foreign_id, link_value, links)) = identity(lib.app, record) else {
        let what = match lib.app {
            SourceApp::Radarr => "TMDB",
            SourceApp::Sonarr => "TVDB",
            _ => "MusicBrainz",
        };
        ctx.tally.skipped(&src.key, "title", name, format!("it has no {what} id"));
        return Ok(());
    };
    let Some(named) = v::s(record, "path").filter(|p| !p.trim().is_empty()) else {
        ctx.tally.skipped(&src.key, "title", name, "it has no folder");
        return Ok(());
    };
    let path = as_rooted(ctx, lib, &named).await;
    // The title, as imported before or as Mediarr has it already: one that was removed and added
    // again is here under another id.
    let linked = lib.by_link.get(&link_value.to_lowercase()).copied();
    let key = (lib.media_type.to_string(), link_value.to_lowercase());
    let planned = ctx.planned_titles.get(&key).cloned();
    let mut detail = None;
    for known in [ctx.mapped(src, "title", &source_id), linked].into_iter().flatten().filter(|t| *t > 0) {
        detail = match ctx.core.library().get_title(known).await {
            Ok(detail) => Some(detail),
            Err(Error::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        break;
    }

    // Two installs in containers can call two folders by one name: the second one's titles are
    // not the version in the first one's folder.
    let own = ctx.mapped(src, "version", &source_id);
    let versions = match (&planned, &detail) {
        (Some(planned), _) => planned.versions.as_slice(),
        (None, Some(detail)) => detail.title.versions.as_slice(),
        (None, None) => &[],
    };
    // A folder no root folder here contains, such as one on a disk of the install's machine,
    // still brings the title over: its version is kept at that path without a root folder.
    let placement = root_for(lib, &path);
    let detached = placement.is_none();
    let print = version_print(lib.app, src, record, &path, detached);
    // One it became together with an install that goes before it is that one's.
    let shared = own.is_some_and(|id| lib.goes_before(src, id, true).is_some());
    let found = own
        .filter(|_| !shared)
        .and_then(|id| versions.iter().find(|v| v.id == id))
        .or_else(|| versions.iter().find(|v| trimmed(&v.path) == trimmed(&path)))
        .map(|v| v.id);
    let before = ctx.print_before(src, "version", &source_id).filter(|_| !shared).map(str::to_string);
    let mut changes = Changes::since(before.as_deref(), &print);
    let source_numeric = v::i(record, "id").unwrap_or(0);
    let mut nodes = match lib.app {
        SourceApp::Sonarr => {
            series_nodes(record, lib.children.get(&source_numeric).map(Vec::as_slice).unwrap_or(&[]))
        }
        SourceApp::Lidarr => artist_nodes(
            lib.children.get(&source_numeric).map(Vec::as_slice).unwrap_or(&[]),
            lib.tracks.get(&source_numeric).map(Vec::as_slice).unwrap_or(&[]),
        ),
        _ => Vec::new(),
    };
    let item_count: usize = nodes.iter().map(Node::count).sum();
    let source_files: Vec<&Value> = lib.files.get(&source_numeric).cloned().unwrap_or_default();
    // Whether the install changed it since is not known of one that was imported by a version that
    // noted nothing: it stays removed then as well.
    let unnoted = own.filter(|_| !shared && ctx.unnoted(src, "version", &source_id));
    if own.is_some() && found.is_none() && (unnoted.is_some() || before.is_some() && !changes.any()) {
        // The title, or the version of it this install is, was removed here and stays so.
        if let Some(own) = unnoted {
            ctx.remember_quietly(src, "version", &source_id, own, &print).await?;
        }
        ctx.tally.found(&src.key, "version", 1);
        ctx.tally.found(&src.key, "item", item_count);
        ctx.tally.found(&src.key, "mediaFile", source_files.len());
        // Its folder is this install's all the same: what another one has there stays left out.
        ctx.folders.entry((lib.app, trimmed(&path).to_string())).or_insert_with(|| src.instance.clone());
        let title = planned.as_ref().map(|p| p.id).or_else(|| detail.as_ref().map(|d| d.title.id));
        if let Some(title) = title {
            ctx.tally.unchanged(&src.key, "title");
            ctx.remember(src, "title", &source_id, title).await?;
            let version = version_name(src, &lib.default_version);
            ctx.tally.left_removed(&src.key, "version", format!("{name}: {version}"));
            ctx.tally.left_with_theirs(&src.key, "item", 0, item_count);
        } else {
            ctx.tally.left_removed(&src.key, "title", name);
            ctx.tally.left_with_theirs(&src.key, "version", 1, 0);
            ctx.tally.left_with_theirs(&src.key, "item", item_count, 0);
            ctx.removed_titles.insert(Ctx::key(src, "title", &source_id), path.clone());
            ctx.set_aside(src, "title", &source_id);
        }
        ctx.tally.left_with_theirs(&src.key, "mediaFile", source_files.len(), 0);
        ctx.set_aside(src, "version", &source_id);
        return Ok(());
    }
    if let Some(other) = taken_by(ctx, src, lib, versions, own, &path) {
        let other = crate::source::key_of(lib.app, &other);
        ctx.tally.skipped(&src.key, "title", name, format!("{other} has it in the same folder, {path}"));
        *lib.taken.entry((parent_folder(&path), other)).or_default() += 1;
        ctx.set_aside(src, "title", &source_id);
        ctx.set_aside(src, "version", &source_id);
        return Ok(());
    }
    ctx.folders.insert((lib.app, trimmed(&path).to_string()), src.instance.clone());
    if let Some(why) = v::i(record, "id").and_then(|id| src.incomplete.get(&id)) {
        ctx.tally.failed(
            &src.key,
            "title",
            name,
            format!("it could not be read completely ({why}); nothing of it was changed here, import again"),
        );
        ctx.set_aside(src, "title", &source_id);
        return Ok(());
    }
    let (root_id, folder) = placement.unwrap_or((0, String::new()));
    if detached {
        *lib.detached.entry(parent_folder(&path)).or_default() += 1;
    }
    ctx.tally.found(&src.key, "version", 1);
    ctx.tally.found(&src.key, "item", item_count);
    ctx.tally.found(&src.key, "mediaFile", source_files.len());

    let items = match (&planned, &detail) {
        (Some(planned), _) => planned.items.as_slice(),
        (None, Some(detail)) => detail.items.as_slice(),
        (None, None) => &[],
    };
    let order = recall_all(ctx, src, items, &mut nodes, found.is_none() || shared);
    // A version whose quality profile was not here when it came over got another in its place. It
    // gets its own as soon as that is here, unless another was chosen for it since.
    let wanted = v::i(record, "qualityProfileId").filter(|p| *p > 0);
    let stand_in = ctx.lacks(src, "version", &source_id).filter(|_| !shared).map(str::to_string);
    let waiting = stand_in
        .is_some_and(|stand_in| versions.iter().any(|v| Some(v.id) == found && profile_text(v) == stand_in));
    changes.profile |=
        waiting && wanted.is_some_and(|p| ctx.mapped(src, "qualityProfile", &p.to_string()).is_some());
    if before.is_some() && changes.any() {
        ctx.tally.updated(&src.key, "title", format!("{name} ({})", changes.named()));
    }
    // A version that is not here is added with all there is to it.
    let changes = if found.is_some() { changes } else { Changes::since(None, &print) };

    let mut without_profile = false;
    let profile = match wanted.filter(|_| changes.profile || waiting) {
        Some(p) => match ctx.mapped(src, "qualityProfile", &p.to_string()) {
            Some(target) => Some(target),
            None => {
                without_profile = true;
                ctx.tally.unmapped(
                    &src.key,
                    "library",
                    format!("quality profile #{p}"),
                    None,
                    "the quality profile is not in Mediarr; a title that is added gets the media type's first",
                );
                None
            }
        },
        None => None,
    };
    let tags = if changes.tags { tags_for(ctx, src, record).await? } else { Vec::new() };
    let monitored = v::b(record, "monitored").unwrap_or(true);
    let data = version_data(lib.app, record);

    if ctx.dry_run {
        // What was remembered of a title that is gone since counts for nothing.
        if detail.is_none() && planned.is_none() {
            ctx.tally.imported(&src.key, "title");
        } else if changes.any() {
            ctx.tally.merged(&src.key, "title");
        } else {
            ctx.tally.unchanged(&src.key, "title");
        }
        let mut here = match (planned, detail) {
            (Some(planned), _) => planned,
            (None, Some(d)) => PlannedTitle {
                id: d.title.id,
                name: d.title.name,
                year: d.title.year,
                versions: d.title.versions,
                items: d.items,
            },
            (None, None) => PlannedTitle {
                id: ctx.placeholder(),
                name: name.to_string(),
                year: v::i32_of(record, "year"),
                versions: Vec::new(),
                items: Vec::new(),
            },
        };
        let title_id = here.id;
        let found = found.and_then(|id| here.versions.iter().position(|v| v.id == id));
        if found.is_none() {
            ctx.tally.imported(&src.key, "version");
        } else if changes.any() {
            ctx.tally.merged(&src.key, "version");
        } else {
            ctx.tally.unchanged(&src.key, "version");
        }
        let mut moves = Moves::default();
        follow_moves(&mut here.items, &order, None, &nodes, &mut moves);
        let mut sorted = Sorted::default();
        sorted.sort(&here.items, &order, None, &nodes, None);
        sorted.tell(ctx, src, name, moves.parents.len());
        for (parent, new) in std::mem::take(&mut sorted.new) {
            for _ in 0..new.iter().map(count_items).sum() {
                ctx.tally.imported(&src.key, "item");
            }
            plan_items(ctx, &mut here.items, title_id, parent, new);
        }
        for _ in &moves.parents {
            ctx.tally.imported(&src.key, "item");
        }
        let version = match found {
            Some(at) => {
                // A version keeps its own folder where the install's is in no root folder here.
                let version = &mut here.versions[at];
                if !detached && (changes.folder || changes.rooted && version.root_folder_id.is_none()) {
                    version.path.clone_from(&path);
                }
                version.clone()
            }
            None => {
                let wanted = version_name(src, &lib.default_version);
                let taken = here.versions.iter().any(|v| v.name.eq_ignore_ascii_case(&wanted));
                let version = Version {
                    id: ctx.placeholder(),
                    title_id,
                    name: if taken { format!("{wanted} ({})", src.key) } else { wanted },
                    position: i32::try_from(here.versions.len()).unwrap_or(i32::MAX),
                    profile_id: profile,
                    root_folder_id: (!detached).then_some(root_id),
                    path: path.clone(),
                    monitored,
                    data,
                    tags,
                    added_at: mediarr_db::now(),
                };
                here.versions.push(version.clone());
                version
            }
        };
        let mut item_of = HashMap::new();
        sources_of(&nodes, &mut item_of);
        item_of.retain(|source, _| !sorted.lost_sources.contains(source));
        let adopting = Adopting {
            title_id,
            title: name,
            version_id: Some(version.id).filter(|id| *id > 0),
            root_folder_id: version.root_folder_id,
            rooted: !detached || version.root_folder_id.is_some(),
            folder: &version.path,
            folders: Folders { named: &named, rooted: &path },
        };
        adopt_files(ctx, src, lib, &adopting, &source_files, &item_of).await?;
        ctx.remember(src, "title", &source_id, title_id).await?;
        ctx.remember_quietly(src, "version", &source_id, version.id, &print).await?;
        ctx.planned_titles.insert(key, here);
        lib.by_link.insert(link_value.to_lowercase(), title_id);
        return Ok(());
    }

    let single_folder = !folder.contains(['/', '\\']);
    let version_name_wanted = version_name(src, &lib.default_version);
    // What of the items was put in just now.
    let mut made = HashSet::new();
    let (detail, version) = match detail {
        None => {
            let year = v::i32_of(record, "year").filter(|y| (1..=9999).contains(y));
            let new = NewTitle {
                media_type: lib.media_type.to_string(),
                foreign_id: foreign_id.clone(),
                name: name.to_string(),
                sort_name: None,
                year,
                overview: v::s(record, "overview").filter(|o| !o.trim().is_empty()),
                data: {
                    let mut d = title_data(lib.app, record);
                    if lib.app == SourceApp::Lidarr
                        && let Some(p) = v::i(record, "metadataProfileId")
                            .and_then(|p| ctx.mapped(src, "metadataProfile", &p.to_string()))
                            .filter(|p| *p > 0)
                        && let Some(obj) = d.as_object_mut()
                    {
                        obj.insert("metadataProfileId".into(), json!(p));
                    }
                    d
                },
                items: nodes.iter().map(Node::new_item).collect(),
                versions: vec![NewVersion {
                    name: version_name_wanted.clone(),
                    root_folder_id: root_id,
                    folder: (!detached).then(|| {
                        if single_folder {
                            folder.clone()
                        } else {
                            folder.rsplit(['/', '\\']).next().unwrap_or(&folder).to_string()
                        }
                    }),
                    profile_id: profile.filter(|p| *p > 0),
                    monitored,
                    data: data.clone(),
                    tags: real(tags.clone()),
                    detached_path: detached.then(|| path.clone()),
                }],
                tags: Vec::new(),
                links: links.into_iter().collect(),
            };
            let detail = ctx.core.library().add_title(new).await?;
            ctx.tally.imported(&src.key, "title");
            ctx.tally.imported(&src.key, "version");
            for _ in 0..item_count {
                ctx.tally.imported(&src.key, "item");
            }
            let mut version = detail
                .title
                .versions
                .first()
                .cloned()
                .ok_or_else(|| Error::Internal("a title was added without its version".into()))?;
            if !single_folder && !detached {
                version = ctx
                    .core
                    .library()
                    .update_version(
                        version.id,
                        VersionChange { folder: Some(path.clone()), ..Default::default() },
                    )
                    .await?;
            }
            (detail, version)
        }
        Some(detail) => {
            if changes.any() {
                ctx.tally.merged(&src.key, "title");
            } else {
                ctx.tally.unchanged(&src.key, "title");
            }
            let version = existing_version(
                ctx,
                src,
                &detail,
                found,
                changes,
                &path,
                &version_name_wanted,
                (!detached).then_some(root_id),
                profile,
                monitored,
                &data,
                &tags,
                &folder,
                single_folder,
            )
            .await?;
            let mut items = detail.items.clone();
            let mut moves = Moves::default();
            follow_moves(&mut items, &order, None, &nodes, &mut moves);
            let mut added = moves.parents.len();
            if !moves.parents.is_empty() || !moves.changes.is_empty() {
                store_moves(ctx, detail.title.id, moves).await;
                items = ctx.core.library().get_title(detail.title.id).await?.items;
            }
            let mut sorted = Sorted::default();
            sorted.sort(&items, &order, None, &nodes, None);
            sorted.tell(ctx, src, name, added);
            for (parent, items) in std::mem::take(&mut sorted.new) {
                let (count, failed) = add_missing(ctx, detail.title.id, parent, items).await;
                added += count;
                for why in failed {
                    ctx.tally.failed(&src.key, "item", name, why);
                }
            }
            for _ in 0..added {
                ctx.tally.imported(&src.key, "item");
            }
            made = std::mem::take(&mut sorted.made);
            let detail = ctx.core.library().get_title(detail.title.id).await?;
            complete_names(ctx, lib.app, &detail.title, record).await?;
            (detail, version)
        }
    };
    let title_id = detail.title.id;
    lib.by_link.insert(link_value.to_lowercase(), title_id);
    // A title that several installs have is as old as at the one that had it first.
    if let Some(added_at) = v::added(record, "added").filter(|at| *at < detail.title.added_at) {
        ctx.core.library().set_added_at(title_id, added_at).await?;
    }

    // Mapping and monitoring of the items in this version.
    let mut placed = Placed::default();
    placed.place(&detail.items, &order, (None, &nodes), version.id, &made, None);
    let library = ctx.core.library();
    if !placed.chosen_releases.is_empty() {
        library.set_items_monitored(version.id, &placed.chosen_releases, true, false).await?;
    }
    if !placed.albums_on.is_empty() {
        library.set_items_monitored(version.id, &placed.albums_on, true, true).await?;
    }
    if !placed.albums_off.is_empty() {
        library.set_items_monitored(version.id, &placed.albums_off, false, true).await?;
    }
    if !placed.monitored.is_empty() {
        library.set_items_monitored(version.id, &placed.monitored, true, false).await?;
    }
    if !placed.unmonitored.is_empty() {
        library.set_items_monitored(version.id, &placed.unmonitored, false, false).await?;
    }
    let item_of: HashMap<String, i64> = placed.ids.iter().map(|(s, id, _)| (s.clone(), *id)).collect();
    for (source, id, print) in &placed.ids {
        ctx.remember_quietly(src, "item", source, *id, print).await?;
    }
    ctx.remember(src, "title", &source_id, title_id).await?;
    let print = if without_profile { lacking(&print, profile_text(&version)) } else { print };
    ctx.remember_quietly(src, "version", &source_id, version.id, &print).await?;

    let adopting = Adopting {
        title_id,
        title: &detail.title.name,
        version_id: Some(version.id),
        root_folder_id: version.root_folder_id,
        rooted: version.root_folder_id.is_some(),
        folder: &version.path,
        folders: Folders { named: &named, rooted: &path },
    };
    adopt_files(ctx, src, lib, &adopting, &source_files, &item_of).await
}

/// The source ids of the nodes and of everything below them.
fn sources_of(nodes: &[Node], out: &mut HashMap<String, i64>) {
    for node in nodes {
        out.extend(node.source.clone().map(|s| (s, 0)));
        sources_of(&node.children, out);
    }
}

/// A title's folder as the install names it and as the root folders here do.
#[derive(Clone, Copy)]
struct Folders<'a> {
    named: &'a str,
    rooted: &'a str,
}

/// The path of a title's folder below the root folder that contains it here. A root folder is
/// kept at the place a link leads to, so a folder an install names through a link is looked for
/// there; one that no root folder contains either way stays as it is named.
async fn as_rooted(ctx: &Ctx, lib: &Library<'_>, path: &str) -> String {
    let folder = Path::new(trimmed(path));
    let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else { return path.to_string() };
    if root_for(lib, path).is_some() || !folder.is_absolute() {
        return path.to_string();
    }
    // The folder above is followed, not the title's own: one that is a link counts where it is.
    let real = ctx.core.fs().real_path(parent).await.join(name);
    lib.real_roots
        .iter()
        .find_map(|(real_root, root)| {
            let rest = real.strip_prefix(real_root).ok()?.to_str()?;
            (!rest.is_empty()).then(|| format!("{}{MAIN_SEPARATOR}{rest}", trimmed(root)))
        })
        .unwrap_or_else(|| path.to_string())
}

/// Why a file that is of no episode or track is left out. Recorded without one, it would count
/// as a file nothing needs; a rescan finds out by its name what it is.
fn belongs_to_nothing(kind: ReleaseKind) -> &'static str {
    match kind {
        ReleaseKind::Music => "it belongs to no track that is known: rescan the artist here to add it",
        _ => "it belongs to no episode that is known: rescan the series here to add it",
    }
}

fn count_items(item: &NewItem) -> usize {
    1 + item.children.iter().map(count_items).sum::<usize>()
}

/// The version of an existing title this install is: the one of the id `found`, of which only
/// what the install changed is written, or a new one.
#[allow(clippy::too_many_arguments)]
async fn existing_version(
    ctx: &mut Ctx,
    src: &SourceData,
    detail: &TitleDetail,
    found: Option<i64>,
    changes: Changes,
    path: &str,
    wanted_name: &str,
    root_id: Option<i64>,
    profile: Option<i64>,
    monitored: bool,
    data: &Value,
    tags: &[i64],
    folder: &str,
    single_folder: bool,
) -> Result<Version> {
    let versions = &detail.title.versions;
    let library = ctx.core.library();
    match found.and_then(|id| versions.iter().find(|v| v.id == id)) {
        Some(version) => {
            if changes.any() {
                ctx.tally.merged(&src.key, "version");
            } else {
                ctx.tally.unchanged(&src.key, "version");
            }
            // A root folder that contains it now is for a version that has none yet.
            let elsewhere = (changes.folder || changes.rooted && version.root_folder_id.is_none())
                && trimmed(&version.path) != trimmed(path);
            let change = VersionChange {
                profile_id: profile.filter(|p| *p > 0),
                monitored: changes.monitored.then_some(monitored),
                data: changes.data.then(|| data.clone()),
                tags: changes.tags.then(|| real(tags.to_vec())),
                // A folder no root folder contains cannot be given to a version that has one.
                folder: (root_id.is_some() && elsewhere).then(|| path.to_string()),
                ..Default::default()
            };
            if change == VersionChange::default() {
                return Ok(version.clone());
            }
            library.update_version(version.id, change).await
        }
        None => {
            let name = if versions.iter().any(|v| v.name.eq_ignore_ascii_case(wanted_name)) {
                format!("{wanted_name} ({})", src.key)
            } else {
                wanted_name.to_string()
            };
            let new = NewVersion {
                name,
                root_folder_id: root_id.unwrap_or(0),
                folder: root_id.is_some().then(|| {
                    if single_folder {
                        folder.to_string()
                    } else {
                        folder.rsplit(['/', '\\']).next().unwrap_or(folder).to_string()
                    }
                }),
                profile_id: profile.filter(|p| *p > 0),
                monitored,
                data: data.clone(),
                tags: real(tags.to_vec()),
                detached_path: root_id.is_none().then(|| path.to_string()),
            };
            let mut version = library.add_version(detail.title.id, new).await?;
            ctx.tally.imported(&src.key, "version");
            if !single_folder && root_id.is_some() {
                version = library
                    .update_version(
                        version.id,
                        VersionChange { folder: Some(path.to_string()), ..Default::default() },
                    )
                    .await?;
            }
            Ok(version)
        }
    }
}

/// The version files are recorded for.
struct Adopting<'a> {
    title_id: i64,
    title: &'a str,
    /// None for a version a dry run would add.
    version_id: Option<i64>,
    root_folder_id: Option<i64>,
    /// Whether it is in a root folder here. The folder of one that is not is on a disk this
    /// machine may not have, so nothing is looked for in it.
    rooted: bool,
    folder: &'a str,
    folders: Folders<'a>,
}

/// Whether a file is at `path`, as far as can be told: one that cannot be looked at counts as
/// there.
async fn is_there(ctx: &Ctx, path: &str) -> bool {
    match ctx.core.fs().metadata(Path::new(path)).await {
        Err(e) => !matches!(e.io_kind(), Some(ErrorKind::NotFound | ErrorKind::NotADirectory)),
        Ok(_) => true,
    }
}

/// The fingerprint of a file: where it is, what it is of and what the install knows of it,
/// but not what an analysis of it said.
fn file_print(lib: &Library<'_>, file: &Value, absolute: &str) -> String {
    let mut items = v::i(file, "id").and_then(|id| lib.file_items.get(&id)).cloned().unwrap_or_default();
    items.sort();
    let named = [
        "size",
        "releaseGroup",
        "edition",
        "sceneName",
        "originalFilePath",
        "indexerFlags",
        "releaseType",
        "dateAdded",
    ];
    print::of(&json!([
        absolute,
        items,
        file_quality(lib.kind, file),
        languages(lib.kind, file),
        print::picked(file, &named),
    ]))
}

/// Records the files of the source as files of the version, where they are.
async fn adopt_files(
    ctx: &mut Ctx,
    src: &SourceData,
    lib: &mut Library<'_>,
    version: &Adopting<'_>,
    source_files: &[&Value],
    item_of: &HashMap<String, i64>,
) -> Result<()> {
    let present = match version.version_id {
        Some(id) => ctx.core.files().of_version(id).await?,
        None => Vec::new(),
    };
    let root = lib.roots.iter().find(|(root, _)| inside(root, version.folder)).map(|(root, _)| root.clone());
    let mut listed = HashSet::new();
    let mut typed = Vec::new();
    for file in source_files {
        let Some(file_id) = v::source_id(file) else { continue };
        listed.insert(file_id.clone());
        let numeric = v::i(file, "id").unwrap_or(0);
        let absolute = v::s(file, "path").or_else(|| {
            v::s(file, "relativePath")
                .map(|r| format!("{}/{}", trimmed(version.folders.rooted), r.trim_start_matches(['/', '\\'])))
        });
        let Some(absolute) = absolute else {
            ctx.tally.skipped(&src.key, "mediaFile", format!("#{file_id}"), "it has no path");
            continue;
        };
        let print = file_print(lib, file, &absolute);
        let settled = ctx.same(src, "mediaFile", &file_id, &print);
        let kept = settled.and_then(|id| present.iter().find(|f| f.id == id));
        if let Some(kept) = kept {
            ctx.tally.unchanged(&src.key, "mediaFile");
            let at = format!("{}/{}", trimmed(version.folder), kept.relative_path);
            if version.rooted
                && let Some(root) = &root
            {
                lib.absent.entry(root.clone()).or_default().1 += 1;
            }
            if ctx.dry_run {
                ctx.planned_files.insert(at);
            }
            typed.extend(with_release_type(kept, file).map(|new| (kept.id, new)));
            continue;
        }
        // A file the install names through a link is in the folder under the install's name for it.
        let inside_folder = relative(version.folder, &absolute).or_else(|| {
            relative(version.folders.named, &absolute)
                .filter(|_| trimmed(version.folder) == trimmed(version.folders.rooted))
        });
        let Some(relative_path) = inside_folder else {
            // One that was deleted or replaced here after its title was moved here.
            if settled.is_some() {
                ctx.tally.left_removed(&src.key, "mediaFile", &absolute);
                continue;
            }
            ctx.tally.skipped(
                &src.key,
                "mediaFile",
                &absolute,
                format!("it is not inside the folder of {} ({})", version.title, version.folder),
            );
            continue;
        };
        if settled.is_some() {
            // One a scan recorded again since is here under another id.
            if let Some(again) = present.iter().find(|f| f.relative_path == relative_path) {
                ctx.tally.unchanged(&src.key, "mediaFile");
                ctx.remember_quietly(src, "mediaFile", &file_id, again.id, &print).await?;
                typed.extend(with_release_type(again, file).map(|new| (again.id, new)));
                continue;
            }
            // One that was deleted or replaced here is not at its place any more, and stays away.
            let at = format!("{}/{relative_path}", trimmed(version.folder));
            if !version.rooted || !is_there(ctx, &at).await {
                ctx.tally.left_removed(&src.key, "mediaFile", &relative_path);
                continue;
            }
        }
        let mut item_ids: Vec<i64> = lib
            .file_items
            .get(&numeric)
            .map(|sources| sources.iter().filter_map(|s| item_of.get(s).copied()).collect())
            .unwrap_or_default();
        let existing = ctx
            .mapped(src, "mediaFile", &file_id)
            .and_then(|id| present.iter().find(|f| f.id == id))
            .or_else(|| present.iter().find(|f| f.relative_path == relative_path));
        if item_ids.is_empty() && lib.kind != ReleaseKind::Movie {
            // What is known here of a file is not given up for nothing.
            match existing.filter(|f| !f.item_ids.is_empty()) {
                Some(known) => item_ids = known.item_ids.clone(),
                None => {
                    ctx.tally.skipped(&src.key, "mediaFile", &absolute, belongs_to_nothing(lib.kind));
                    continue;
                }
            }
        }
        if version.rooted {
            let at = format!("{}/{relative_path}", trimmed(version.folder));
            let there = is_there(ctx, &at).await;
            if let Some(root) = &root {
                let (absent, all) = lib.absent.entry(root.clone()).or_default();
                *absent += usize::from(!there);
                *all += 1;
            }
            if !there {
                ctx.tally.skipped(&src.key, "mediaFile", &at, "it is not at this path on this machine");
                continue;
            }
        }
        if ctx.dry_run {
            ctx.planned_files.insert(format!("{}/{relative_path}", trimmed(version.folder)));
            match existing {
                Some(_) => ctx.tally.merged(&src.key, "mediaFile"),
                None => ctx.tally.imported(&src.key, "mediaFile"),
            }
            if ctx.changed(src, "mediaFile", &file_id, &print) {
                ctx.tally.updated(&src.key, "mediaFile", &relative_path);
            }
            continue;
        }
        let (quality, quality_name) = file_quality(lib.kind, file);
        let size = v::i(file, "size").unwrap_or(0);
        let mut info = media_info(src.app, v::get(file, "mediaInfo"));
        // Mediarr's own analysis of the same file is not given up for the install's.
        if info.as_ref().is_some_and(|m| m.schema_revision < SCHEMA_REVISION)
            && let Some(own) = existing
                .filter(|f| f.size == size)
                .and_then(|f| f.media_info.as_ref())
                .filter(|m| m.schema_revision >= SCHEMA_REVISION)
        {
            info = Some(own.clone());
        }
        let Some(version_id) = version.version_id else { continue };
        let new = NewMediaFile {
            title_id: version.title_id,
            version_id,
            item_ids,
            relative_path: relative_path.clone(),
            size,
            quality,
            quality_name,
            languages: languages(lib.kind, file),
            custom_formats: Vec::new(),
            custom_format_score: 0,
            media_info: info,
            release_group: v::s(file, "releaseGroup").filter(|g| !g.is_empty()),
            edition: v::s(file, "edition").filter(|e| !e.is_empty()),
            scene_name: v::s(file, "sceneName").filter(|s| !s.is_empty()),
            original_path: v::s(file, "originalFilePath").filter(|s| !s.is_empty()),
            release_type: release_type(file).or_else(|| existing.and_then(|f| f.release_type.clone())),
            indexer_flags: flags(lib.kind, file)
                .or_else(|| existing.map(|f| f.indexer_flags.clone()))
                .unwrap_or_default(),
        };
        let added_at = v::added(file, "dateAdded");
        let files = ctx.core.files();
        let outcome = match (existing, added_at) {
            (Some(found), _) => match files.update(found.id, new).await {
                Ok(stored) => match added_at.filter(|at| *at != stored.added_at) {
                    Some(at) => files.set_added_at(stored.id, at).await,
                    None => Ok(stored),
                }
                .map(|f| (f, false)),
                Err(e) => Err(e),
            },
            (None, Some(at)) => files.add_as_of(new, at).await.map(|f| (f, true)),
            (None, None) => files.add(new).await.map(|f| (f, true)),
        };
        match outcome {
            Ok((stored, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "mediaFile");
                } else {
                    ctx.tally.merged(&src.key, "mediaFile");
                }
                ctx.remember_as(src, "mediaFile", &file_id, stored.id, &relative_path, &print).await?;
                lib.brought.entry(stored.id).or_default().push(file_id);
            }
            Err(e) => ctx.tally.failed(&src.key, "mediaFile", &relative_path, e.to_string()),
        }
    }
    if !typed.is_empty() && !ctx.dry_run {
        ctx.core.files().update_many(typed).await?;
    }
    drop_replaced(ctx, src, version, &lib.brought, &present, &listed).await
}

/// Takes out of a version what this install brought before and no longer has, such as a file
/// it has replaced with a better one since, where the file is gone from the disk as well.
/// Nothing on disk is touched, and nothing stops being monitored.
async fn drop_replaced(
    ctx: &mut Ctx,
    src: &SourceData,
    version: &Adopting<'_>,
    brought: &HashMap<i64, Vec<String>>,
    present: &[MediaFile],
    listed: &HashSet<String>,
) -> Result<()> {
    if !version.rooted {
        return Ok(());
    }
    let unlisted: Vec<&MediaFile> = present
        .iter()
        .filter(|f| brought.get(&f.id).is_some_and(|ids| !ids.iter().any(|id| listed.contains(id))))
        .collect();
    if unlisted.is_empty() {
        return Ok(());
    }
    // A disk that is away says nothing about what is on it.
    let folder = Path::new(version.folder);
    if ctx.core.root_folders().refusal(version.root_folder_id, version.folder).await?.is_some()
        || !ctx.core.fs().metadata(folder).await.is_ok_and(|m| m.is_dir())
    {
        return Ok(());
    }
    let mut gone = Vec::new();
    for file in unlisted {
        if is_there(ctx, &format!("{}/{}", trimmed(version.folder), file.relative_path)).await {
            continue;
        }
        if !ctx.dry_run {
            ctx.core.files().remove(file.id).await?;
        }
        gone.push(file.relative_path.as_str());
    }
    if !gone.is_empty() {
        ctx.tally.unmapped(
            &src.key,
            format!("library: {}", version.title),
            "files",
            Some(gone.join(", ")),
            "the install no longer has this and it is not on the disk, so the library does not list it any \
             more; no file is deleted",
        );
    }
    Ok(())
}
