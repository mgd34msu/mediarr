//! The Cardigann engine: indexers described by YAML definitions.
//!
//! The definitions come bundled (see `definitions/NOTICE` for their source and version) and can
//! be joined by custom ones in the data folder. Mediarr never downloads definitions.

pub mod definition;
pub mod dom;
pub mod encoding;
pub mod engine;
pub mod filters;
pub mod json;
pub mod regexes;
pub mod selector;
pub mod template;
pub mod yaml;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

pub use definition::{Definition, DefinitionError};

use crate::http::HttpResponse;

#[derive(rust_embed::RustEmbed)]
#[folder = "definitions/"]
struct Bundled;

/// The newest definition format this engine reads.
pub const MAX_VERSION: u32 = 12;
/// The oldest definition format this engine reads.
pub const MIN_VERSION: u32 = 11;

/// Bundled definitions of trackers upstream now implements in code; they are not offered, and
/// indexers still using one are named by the outdated-definition health check.
pub const BLOCKLIST: &[&str] = &[
    "aither",
    "animeworld",
    "audiobookbay",
    "beyond-hd-oneurl",
    "beyond-hd",
    "blutopia",
    "brsociety",
    "danishbytes",
    "datascene",
    "desitorrents",
    "hdbits",
    "lat-team",
    "mteamtp",
    "mteamtp2fa",
    "reelflix",
    "shareisland",
    "skipthecommercials",
    "tellytorrent",
];

/// Definitions that only Prowlarr's repository has. It states no licence for them, so they cannot
/// come with Mediarr; an indexer that uses one works once its definition is a custom one.
pub const NOT_BUNDLED: &[&str] = &[
    "alingpt",
    "alingpt-api",
    "astratorrent",
    "brasiltracker",
    "deep-water-api",
    "rudub",
    "torrentproject2",
    "tr4ker",
];

/// Why an indexer has no definition, and what gives it one where that is known.
pub fn missing_definition(id: &str) -> String {
    if NOT_BUNDLED.contains(&id) {
        format!(
            "the definition {id:?} is not bundled for licence reasons; the file {id}.yml in the folder Definitions/Custom of the data directory brings it back"
        )
    } else {
        format!("the definition {id:?} is not available")
    }
}

/// Whether an answer is a torrent file. Only a page says by its words or its address whether the
/// session is logged in; judged like a page, every downloaded file would look like a lost session.
pub(crate) fn is_torrent(response: &HttpResponse) -> bool {
    matches!(response.body.as_ref(), [b'd', b'0'..=b'9', ..])
}

/// One definition as listed: where it came from and whether it could be read.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The file name without `.yml`, which indexers refer to.
    pub file: String,
    pub version: u32,
    pub custom: bool,
    pub definition: Result<Arc<Definition>, DefinitionError>,
}

fn version_of(path: &str) -> Option<(u32, String)> {
    let (dir, file) = path.split_once('/')?;
    let version = dir.strip_prefix('v')?.parse().ok()?;
    Some((version, file.strip_suffix(".yml")?.to_string()))
}

/// Every bundled definition file: `(version, file, text)`.
pub fn bundled_files() -> Vec<(u32, String, String)> {
    let mut out = Vec::new();
    for path in Bundled::iter() {
        let Some((version, file)) = version_of(&path) else { continue };
        if !(MIN_VERSION..=MAX_VERSION).contains(&version) {
            continue;
        }
        if let Some(content) = Bundled::get(&path) {
            out.push((version, file, String::from_utf8_lossy(&content.data).into_owned()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    out
}

/// The bundled definitions, each at the newest version there is of it.
pub fn bundled() -> &'static BTreeMap<String, Entry> {
    static BUNDLED: LazyLock<BTreeMap<String, Entry>> = LazyLock::new(|| {
        let mut out: BTreeMap<String, Entry> = BTreeMap::new();
        for (version, file, text) in bundled_files() {
            if out.get(&file).is_some_and(|e| e.version > version) {
                continue;
            }
            let definition = Definition::parse(&format!("v{version}/{file}.yml"), &text).map(Arc::new);
            out.insert(file.clone(), Entry { file, version, custom: false, definition });
        }
        out
    });
    &BUNDLED
}

/// Custom definitions read from the data folder, added to the bundled ones; a custom file of
/// the same name takes the bundled one's place.
pub fn with_custom(custom: Vec<(String, String)>) -> BTreeMap<String, Entry> {
    let mut all = bundled().clone();
    for (file, text) in custom {
        // Filed as the bundled ones are, under the file name without its ending.
        let file = file.strip_suffix(".yml").map(str::to_string).unwrap_or(file);
        let definition = Definition::parse(&format!("Custom/{file}.yml"), &text).map(Arc::new);
        all.insert(file.clone(), Entry { file, version: MAX_VERSION, custom: true, definition });
    }
    all
}
