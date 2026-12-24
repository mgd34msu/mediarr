//! Where the guide is read from: the copy bundled into the binary, or the TRaSH-Guides
//! repository on GitHub.
//!
//! From GitHub, the commit the configured branch (or tag) points at is asked for first, with
//! the ETag of the last answer, so that an unchanged branch costs one small request that
//! GitHub answers with 304. Only when the commit differs from the cached one is the tarball of
//! that commit downloaded; of it only `docs/json/radarr` and `docs/json/sonarr` are kept. The
//! parsed guide is cached in the database with its commit and ETag. When GitHub cannot be
//! reached, the cached guide is used, and without one the bundled copy.

use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

use mediarr_core::{Error, Result};
use mediarr_http::{HttpClient, Request};

use crate::guide::{Guide, Origin};

/// The repository the guide is read from. It is fixed: the outbound gate only lets requests
/// below this path through.
pub const OWNER_REPO: &str = "TRaSH-Guides/Guides";
/// The commit the bundled copy was taken from.
pub const BUNDLED_COMMIT: &str = "6056d757c128dceb22449a9c002b53334798e7de";
/// The largest tarball read, in bytes. The whole repository is about a tenth of this.
const TARBALL_LIMIT: usize = 400 * 1024 * 1024;

#[derive(rust_embed::RustEmbed)]
#[folder = "guide/"]
struct Bundled;

/// The guide built into this binary.
pub fn bundled() -> Guide {
    let mut files = BTreeMap::new();
    for name in Bundled::iter().filter(|name| name.ends_with(".json")) {
        if let Some(file) = Bundled::get(&name) {
            files.insert(name.to_string(), file.data.into_owned());
        }
    }
    Guide::parse(Origin::Bundled, Some(BUNDLED_COMMIT.to_string()), &files)
}

/// Whether text can be a branch, a tag or a commit of the repository: what goes into the
/// address of the requests.
pub fn valid_ref(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 200
        && !text.contains("..")
        && !text.starts_with('/')
        && !text.ends_with('/')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// Whether the ref is a full commit id, which needs no lookup.
pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// What asking GitHub for the commit of a ref came to.
#[derive(Debug)]
pub enum Head {
    /// The ref points at this commit; with the ETag of the answer.
    Commit { sha: String, etag: Option<String> },
    /// Nothing changed since the answer with the ETag that was sent.
    Unchanged,
}

/// Asks GitHub which commit `reference` points at.
pub async fn head(http: &HttpClient, reference: &str, etag: Option<&str>) -> Result<Head> {
    if is_commit(reference) {
        return Ok(Head::Commit { sha: reference.to_ascii_lowercase(), etag: None });
    }
    let url = format!("https://api.github.com/repos/{OWNER_REPO}/commits/{reference}");
    let mut request = Request::get(&url)?
        .header("Accept", "application/vnd.github.sha")?
        .header("X-GitHub-Api-Version", "2022-11-28")?
        .timeout(Duration::from_secs(30));
    if let Some(etag) = etag {
        request = request.header("If-None-Match", etag)?;
    }
    let response = http.execute(request).await?;
    let status = response.status();
    if status.as_u16() == 304 {
        return Ok(Head::Unchanged);
    }
    let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
    let body = response.text().await?;
    if !status.is_success() {
        return Err(Error::Conflict(format!(
            "GitHub answered {status} for {reference} of {OWNER_REPO}: {}",
            body.chars().take(200).collect::<String>()
        )));
    }
    let sha = body.trim().to_ascii_lowercase();
    if !is_commit(&sha) {
        return Err(Error::Conflict(format!("GitHub did not name a commit for {reference}")));
    }
    Ok(Head::Commit { sha, etag })
}

/// Downloads the tarball of a commit and reads the guide from it.
pub async fn download(http: &HttpClient, sha: &str) -> Result<Guide> {
    let url = format!("https://codeload.github.com/{OWNER_REPO}/tar.gz/{sha}");
    let request = Request::get(&url)?.timeout(Duration::from_secs(600));
    let mut response = http.execute(request).await?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Conflict(format!("GitHub answered {status} for the tarball of {sha}")));
    }
    let mut compressed = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if compressed.len() + chunk.len() > TARBALL_LIMIT {
            return Err(Error::Conflict("the guide's tarball is larger than Mediarr reads".into()));
        }
        compressed.extend_from_slice(&chunk);
    }
    let sha = sha.to_string();
    tokio::task::spawn_blocking(move || {
        let (files, commit) = json_files(&compressed)?;
        Ok(Guide::parse(Origin::Github, commit.or(Some(sha)), &files))
    })
    .await
    .map_err(|error| Error::Internal(format!("reading the guide's tarball stopped: {error}")))?
}

/// The guide's JSON files in a gzipped tarball of the repository, named relative to
/// `docs/json`, with the commit GitHub writes into the tarball's global header.
/// The guide's JSON files by name, and the commit the tarball says it is of.
type Unpacked = (BTreeMap<String, Vec<u8>>, Option<String>);

fn json_files(compressed: &[u8]) -> Result<Unpacked> {
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(compressed)
        .take(TARBALL_LIMIT as u64 * 4)
        .read_to_end(&mut tar)
        .map_err(|error| Error::Conflict(format!("the guide's tarball cannot be unpacked: {error}")))?;
    let broken = |what: &str| Error::Conflict(format!("the guide's tarball is broken: {what}"));
    let mut files = BTreeMap::new();
    let mut commit = None;
    let mut long_name: Option<String> = None;
    let mut at = 0usize;
    while at + 512 <= tar.len() {
        let header = &tar[at..at + 512];
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let size = tar_number(&header[124..136]).ok_or_else(|| broken("an entry has no size"))?;
        let size = usize::try_from(size).map_err(|_| broken("an entry is too large"))?;
        let start = at + 512;
        let end = start
            .checked_add(size)
            .filter(|end| *end <= tar.len())
            .ok_or_else(|| broken("an entry is cut off"))?;
        let data = &tar[start..end];
        let kind = header[156];
        match kind {
            b'g' | b'x' => {
                for (key, value) in pax_records(data) {
                    match (kind, key.as_str()) {
                        (b'g', "comment") if is_commit(value.trim()) => {
                            commit = Some(value.trim().to_ascii_lowercase())
                        }
                        (b'x', "path") => long_name = Some(value),
                        _ => {}
                    }
                }
            }
            b'L' => long_name = Some(c_string(data)),
            b'0' | 0 => {
                let name = long_name.take().unwrap_or_else(|| entry_name(header));
                // The first part of every name is the folder GitHub puts the repository in.
                if let Some((_, inside)) = name.split_once('/')
                    && let Some(rest) = inside.strip_prefix("docs/json/")
                    && (rest.starts_with("radarr/") || rest.starts_with("sonarr/"))
                    && rest.ends_with(".json")
                {
                    files.insert(rest.to_string(), data.to_vec());
                }
            }
            _ => {
                long_name = None;
            }
        }
        at = start + size.div_ceil(512) * 512;
    }
    if files.is_empty() {
        return Err(broken("it holds no guide files"));
    }
    Ok((files, commit))
}

fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn entry_name(header: &[u8]) -> String {
    let name = c_string(&header[0..100]);
    let ustar = &header[257..262] == b"ustar";
    let prefix = if ustar { c_string(&header[345..500]) } else { String::new() };
    if prefix.is_empty() { name } else { format!("{prefix}/{name}") }
}

/// A number field of a tar header: octal text, or big-endian binary when the first bit is set.
fn tar_number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        let mut value: u64 = u64::from(field[0] & 0x7f);
        for byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(*byte))?;
        }
        return Some(value);
    }
    let text: String = field.iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

/// The `length key=value\n` records of a pax header.
fn pax_records(data: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < data.len() {
        let Some(space) = data[at..].iter().position(|b| *b == b' ') else { break };
        let Some(length) =
            std::str::from_utf8(&data[at..at + space]).ok().and_then(|n| n.parse::<usize>().ok())
        else {
            break;
        };
        // The length counts its own digits and the space after them.
        if length <= space || length > data.len() - at {
            break;
        }
        let record = &data[at + space + 1..at + length];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(eq) = record.iter().position(|b| *b == b'=') {
            out.push((
                String::from_utf8_lossy(&record[..eq]).into_owned(),
                String::from_utf8_lossy(&record[eq + 1..]).into_owned(),
            ));
        }
        at += length;
    }
    out
}
