//! Paths as download clients give them, and remote path mappings.
//!
//! A client may run on another machine, or in a container, and name its folders as that
//! machine sees them: `/downloads/complete` there may be `/mnt/nas/downloads/complete` here,
//! and a client on Windows names `D:\Downloads`. A remote path mapping says, for one client
//! host, which folder there is which folder here. Paths are compared the way their own system
//! compares them: Windows paths without regard to case or to the kind of slash.

use std::sync::Arc;

/// What system a path belongs to, told from its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Unix,
    Windows,
    /// Neither: relative, or empty.
    Unknown,
}

pub fn kind(path: &str) -> PathKind {
    let bytes = path.as_bytes();
    if path.starts_with('/') {
        PathKind::Unix
    } else if path.starts_with("\\\\")
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        PathKind::Windows
    } else {
        PathKind::Unknown
    }
}

/// Whether `path` is a full path on the machine Mediarr runs on.
pub fn is_local(path: &str) -> bool {
    match kind(path) {
        PathKind::Unix => !cfg!(windows),
        PathKind::Windows => cfg!(windows),
        PathKind::Unknown => false,
    }
}

fn separator(kind: PathKind) -> char {
    if kind == PathKind::Windows { '\\' } else { '/' }
}

/// The parts of a path, without empty ones; a Windows drive or share is the first part.
fn parts(path: &str) -> Vec<&str> {
    path.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".").collect()
}

/// The path with one kind of separator, no doubled or trailing ones, and `..` resolved.
pub fn clean(path: &str) -> String {
    let path = path.trim();
    let kind = kind(path);
    let sep = separator(kind);
    let mut out: Vec<&str> = Vec::new();
    for part in parts(path) {
        if part == ".." {
            if out.len() > usize::from(kind == PathKind::Windows) {
                out.pop();
            }
        } else {
            out.push(part);
        }
    }
    match kind {
        PathKind::Unix => format!("/{}", out.join("/")),
        PathKind::Windows if path.starts_with("\\\\") => format!("\\\\{}", out.join("\\")),
        PathKind::Windows => {
            let joined = out.join("\\");
            if out.len() == 1 { format!("{joined}\\") } else { joined }
        }
        PathKind::Unknown => out.join(&sep.to_string()),
    }
}

/// The path as a folder: cleaned, with a separator at the end.
pub fn as_folder(path: &str) -> String {
    let cleaned = clean(path);
    let sep = separator(kind(&cleaned));
    if cleaned.ends_with(sep) { cleaned } else { format!("{cleaned}{sep}") }
}

fn same_part(kind: PathKind, a: &str, b: &str) -> bool {
    if kind == PathKind::Windows { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// Whether `child` is `parent` or lies inside it.
pub fn contains(parent: &str, child: &str) -> bool {
    let (pk, ck) = (kind(parent), kind(child));
    if pk != ck || pk == PathKind::Unknown {
        return false;
    }
    let (p, c) = (parts(parent), parts(child));
    p.len() <= c.len() && p.iter().zip(&c).all(|(a, b)| same_part(pk, a, b))
}

/// Whether two paths name the same place.
pub fn same(a: &str, b: &str) -> bool {
    contains(a, b) && contains(b, a)
}

/// `base` with the parts of `relative` added, in `base`'s form.
pub fn join(base: &str, relative: &str) -> String {
    let kind = kind(base);
    let sep = separator(kind);
    let mut out = base.trim_end_matches(['/', '\\']).to_string();
    for part in parts(relative) {
        out.push(sep);
        out.push_str(part);
    }
    if out.is_empty() { base.to_string() } else { clean(&out) }
}

/// What lies below `parent` in `child`, when `child` is inside it.
fn below<'a>(parent: &str, child: &'a str) -> Option<Vec<&'a str>> {
    if !contains(parent, child) {
        return None;
    }
    Some(parts(child).into_iter().skip(parts(parent).len()).collect())
}

/// Whether `name` names one thing inside a folder. Joined to a folder, anything else gives the
/// folder itself or a place outside it, which must never be taken for a download.
pub fn is_name(name: &str) -> bool {
    !matches!(name.trim(), "" | "." | "..") && !name.contains(['/', '\\'])
}

/// The last part of a path.
pub fn file_name(path: &str) -> &str {
    parts(path).last().copied().unwrap_or("")
}

/// The folder a path is in.
pub fn parent(path: &str) -> Option<String> {
    let cleaned = clean(path);
    let kind = kind(&cleaned);
    let all = parts(&cleaned);
    if all.len() <= usize::from(kind == PathKind::Windows) {
        return None;
    }
    let up = &all[..all.len() - 1];
    Some(match kind {
        PathKind::Unix => format!("/{}", up.join("/")),
        PathKind::Windows if cleaned.starts_with("\\\\") => format!("\\\\{}", up.join("\\")),
        PathKind::Windows if up.len() == 1 => format!("{}\\", up[0]),
        PathKind::Windows => up.join("\\"),
        PathKind::Unknown => up.join("/"),
    })
}

/// One remote path mapping.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemotePathMapping {
    pub id: i64,
    /// The host of a download client, as it is given in the client's settings.
    pub host: String,
    /// The folder as the client names it.
    pub remote_path: String,
    /// The same folder as this machine names it.
    pub local_path: String,
}

/// The remote path mappings as they were when a piece of work started.
#[derive(Debug, Clone, Default)]
pub struct Remap {
    mappings: Arc<Vec<RemotePathMapping>>,
}

impl Remap {
    pub fn new(mappings: Vec<RemotePathMapping>) -> Self {
        Self { mappings: Arc::new(mappings) }
    }

    pub fn mappings(&self) -> &[RemotePathMapping] {
        &self.mappings
    }

    /// The mapping of `host` whose folder (the one `side` picks) lies closest to `path`, and
    /// what is left of the path below it. Of two for one folder, the one added first.
    fn closest<'a>(
        &self,
        host: &str,
        path: &'a str,
        side: fn(&RemotePathMapping) -> &str,
    ) -> Option<(&RemotePathMapping, Vec<&'a str>)> {
        self.mappings
            .iter()
            .filter(|m| m.host.eq_ignore_ascii_case(host.trim()))
            .filter_map(|m| Some((m, below(side(m), path)?)))
            .min_by_key(|(_, rest)| rest.len())
    }

    /// The path on this machine of `remote`, a path on the client `host`. A path no mapping
    /// covers is given back cleaned.
    pub fn to_local(&self, host: &str, remote: &str) -> String {
        if remote.trim().is_empty() {
            return String::new();
        }
        match self.closest(host, remote, |m| &m.remote_path) {
            Some((mapping, rest)) => join(&mapping.local_path, &rest.join("/")),
            None => clean(remote),
        }
    }

    /// The path on the client `host` of `local`, a path on this machine.
    pub fn to_remote(&self, host: &str, local: &str) -> String {
        if local.trim().is_empty() {
            return String::new();
        }
        match self.closest(host, local, |m| &m.local_path) {
            Some((mapping, rest)) => join(&mapping.remote_path, &rest.join("/")),
            None => clean(local),
        }
    }

    /// Whether some mapping covers `remote` on `host`.
    pub fn maps(&self, host: &str, remote: &str) -> bool {
        self.mappings
            .iter()
            .any(|m| m.host.eq_ignore_ascii_case(host.trim()) && contains(&m.remote_path, remote))
    }
}

/// A name for a file or folder made from a release title: what file systems refuse is replaced.
pub fn clean_file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while out.ends_with(['.', ' ']) {
        out.pop();
    }
    let out = out.trim_start().to_string();
    if out.is_empty() { "download".into() } else { out }
}
