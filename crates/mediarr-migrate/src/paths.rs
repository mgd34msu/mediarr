//! Folders as the installs see them, put where the same folders are on this machine.
//!
//! An install usually runs on another machine, or in a container, and names its library
//! folders as it sees them (`/smbshares/movies`, `/data/tv`, `D:\Films`). A folder mapping
//! says where that folder is here; every path read from the installs is put through the
//! mappings before anything is imported. A path no mapping covers is kept as it is.

use serde_json::Value;

use crate::model::FolderMapping;
use crate::source::SourceData;
use crate::value as v;

/// The fields of the records read that hold a path on the install's machine.
const PATH_FIELDS: &[&str] = &[
    "path",
    "localPath",
    "rootFolderPath",
    "folderPath",
    "video_path",
    "subtitles_path",
    "activeDirectory",
    "activeAnimeDirectory",
];

/// The settings in single documents that hold one, without regard to case, as the database of
/// an install writes their names in lower case.
const PATH_SETTINGS: &[&str] = &["recycleBin", "scriptImportPath", "subfolder_custom"];

/// The settings of download clients that hold one: the folders a client that watches a folder
/// shares with the install. The others are on the machine of the client, for which there are
/// the remote path mappings.
pub const CLIENT_FOLDERS: &[&str] = &["torrentFolder", "nzbFolder", "watchFolder", "strmFolder"];

/// The kind of notification that runs a script, whose `path` is on the install's machine.
pub const SCRIPT_KIND: &str = "CustomScript";

/// At most this many mappings in a plan.
pub const MAPPINGS_MAX: usize = 100;

/// Checks the mappings a plan was given and puts them in the form they are applied in.
pub fn check(given: Vec<FolderMapping>) -> Result<Vec<FolderMapping>, String> {
    if given.len() > MAPPINGS_MAX {
        return Err(format!("a plan takes at most {MAPPINGS_MAX} folder mappings"));
    }
    let mut out: Vec<FolderMapping> = Vec::new();
    for m in given {
        let from = trimmed(m.from.trim()).to_string();
        let to = trimmed(m.to.trim()).to_string();
        if from.is_empty() && to.is_empty() {
            continue;
        }
        if from.is_empty() || to.is_empty() {
            return Err(
                "a folder mapping needs both the install's folder and the folder on this machine".into()
            );
        }
        if from.len() > 4096 || to.len() > 4096 {
            return Err("a folder in a folder mapping can be at most 4096 characters".into());
        }
        if !std::path::Path::new(&to).is_absolute() {
            return Err(format!("{to} is not a full path on this machine; it must start with /"));
        }
        if out.iter().any(|o| same(&o.from, &from)) {
            return Err(format!("the folder {from} is mapped twice"));
        }
        out.push(FolderMapping { from, to });
    }
    // The longest first, so that the innermost folder wins.
    out.sort_by_key(|m| std::cmp::Reverse(m.from.len()));
    Ok(out)
}

/// Puts every path of what was read through the mappings.
pub fn apply(data: &mut SourceData, mappings: &[FolderMapping]) {
    if mappings.is_empty() {
        return;
    }
    for (kind, records) in data.lists.iter_mut() {
        for record in records.iter_mut() {
            map_record(record, mappings);
            match *kind {
                "downloadClient" => map_fields(record, CLIENT_FOLDERS, mappings),
                "notification" => {
                    let script = v::text(record, "implementation").eq_ignore_ascii_case(SCRIPT_KIND);
                    // `mapFrom` is a folder as the install sees it, for which the media server
                    // has the one in `mapTo`.
                    map_fields(record, if script { &["path"] } else { &["mapFrom"] }, mappings);
                }
                _ => {}
            }
        }
    }
    for document in data.objects.values_mut() {
        map_settings(document, mappings);
    }
}

fn map_settings(document: &mut Value, mappings: &[FolderMapping]) {
    let Some(object) = document.as_object_mut() else { return };
    for (key, value) in object {
        match value {
            Value::String(path) if PATH_SETTINGS.iter().any(|s| s.eq_ignore_ascii_case(key)) => {
                if let Some(mapped) = map(path, mappings) {
                    *path = mapped;
                }
            }
            Value::Object(_) => map_settings(value, mappings),
            _ => {}
        }
    }
}

/// Maps the settings `keys` of a provider: in the `fields` list of the API or the `settings`
/// object of the database.
fn map_fields(record: &mut Value, keys: &[&str], mappings: &[FolderMapping]) {
    let known = |name: &str| keys.iter().any(|k| k.eq_ignore_ascii_case(name));
    let put = |value: &mut Value| {
        if let Value::String(path) = value
            && let Some(mapped) = map(path, mappings)
        {
            *path = mapped;
        }
    };
    let Some(object) = record.as_object_mut() else { return };
    if let Some(Value::Array(fields)) = object.get_mut("fields") {
        for field in fields {
            if v::s(field, "name").is_some_and(|name| known(&name))
                && let Some(value) = field.get_mut("value")
            {
                put(value);
            }
        }
    }
    if let Some(Value::Object(settings)) = object.get_mut("settings") {
        for (name, value) in settings {
            if known(name) {
                put(value);
            }
        }
    }
}

fn map_record(record: &mut Value, mappings: &[FolderMapping]) {
    let Some(object) = record.as_object_mut() else { return };
    for field in PATH_FIELDS {
        if let Some(Value::String(path)) = object.get_mut(*field)
            && let Some(mapped) = map(path, mappings)
        {
            *path = mapped;
        }
    }
}

/// The path on this machine, when a mapping covers `path`.
pub fn map(path: &str, mappings: &[FolderMapping]) -> Option<String> {
    for m in mappings {
        let Some(rest) = below(&m.from, path) else { continue };
        let rest = rest.trim_start_matches(slashes(&m.from));
        // On a Windows path a backslash separates folders; elsewhere it is part of a name.
        let rest = if windows(&m.from) { rest.replace('\\', "/") } else { rest.to_string() };
        return Some(if rest.is_empty() {
            m.to.clone()
        } else {
            format!("{}/{rest}", m.to.trim_end_matches(['/', '\\']))
        });
    }
    None
}

fn windows(folder: &str) -> bool {
    folder.contains('\\') || folder.as_bytes().get(1) == Some(&b':')
}

/// What separates the folders of a path of the same system as `folder`.
fn slashes(folder: &str) -> &'static [char] {
    if windows(folder) { &['/', '\\'] } else { &['/'] }
}

/// What is left of `path` after `folder`, when `path` is `folder` or lies inside it. Windows
/// paths are told apart without regard to case and with either slash.
fn below<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    let slashes = slashes(folder);
    // `/` and `D:\` end in a slash already: it is left out here and asked of what follows.
    let stem = folder.trim_end_matches(slashes);
    let head = path.get(..stem.len())?;
    let matches = if windows(folder) {
        head.replace('\\', "/").eq_ignore_ascii_case(&stem.replace('\\', "/"))
    } else {
        head == stem
    };
    if !matches {
        return None;
    }
    let rest = &path[stem.len()..];
    (rest.starts_with(slashes) || rest.is_empty() && !stem.is_empty()).then_some(rest)
}

fn same(a: &str, b: &str) -> bool {
    a.replace('\\', "/").eq_ignore_ascii_case(&b.replace('\\', "/"))
}

/// A folder without the slashes at its end; `/` and `D:\` keep theirs.
fn trimmed(path: &str) -> &str {
    let t = path.trim_end_matches(['/', '\\']);
    let root = t.is_empty() || t.len() == 2 && t.ends_with(':');
    if root && path.len() > t.len() { &path[..t.len() + 1] } else { t }
}
