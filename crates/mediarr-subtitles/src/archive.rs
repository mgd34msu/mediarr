//! Subtitles packed in archives, as providers hand them out: ZIP, RAR, 7-Zip and gzip. The
//! subtitle for the episode (or the film) is picked from what the archive holds, as Bazarr's
//! `get_subtitle_from_archive` picks it.

use std::io::{Cursor, Read};

use mediarr_releases::ReleaseKind;

use crate::format::SubFormat;
use crate::video::{Guess, Video};

/// The most an archive member may unpack to.
const MEMBER_LIMIT: u64 = 64 * 1024 * 1024;
/// The most that is kept of one archive, the archives inside it included. Anyone can upload an
/// archive to a subtitle site, and a small one can unpack to very much.
const TOTAL_LIMIT: u64 = 100 * 1024 * 1024;
/// The most files taken out of one archive, the archives inside it included.
const FILE_LIMIT: usize = 1000;
/// The most that may be decoded only to get past files that are not kept, in the archives
/// whose files are compressed as one stream.
const PASS_LIMIT: u64 = 1024 * 1024 * 1024;
/// The most memory one decoder may take for its dictionary.
const DICTIONARY_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Rar,
    SevenZip,
    Gzip,
}

/// What kind of archive the bytes are, if they are one.
pub fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if bytes.starts_with(b"Rar!\x1a\x07") {
        Some(Kind::Rar)
    } else if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        Some(Kind::SevenZip)
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        Some(Kind::Gzip)
    } else {
        None
    }
}

/// One file in an archive.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub data: Vec<u8>,
}

pub fn is_subtitle_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or_default();
    SubFormat::from_extension(ext).is_some() || ext == "sub" || ext == "txt"
}

/// The subtitle files in the archive. Nested archives are opened as well. Only these are
/// unpacked, and only as much of them as [`TOTAL_LIMIT`] and [`FILE_LIMIT`] allow.
pub fn members(bytes: &[u8]) -> Result<Vec<Member>, String> {
    unpack(bytes, zip_name)
}

/// [`members`] of an archive from a Chinese site, where a name that is not UTF-8 is in GBK or
/// Big5. A short name does not tell that by itself, and it carries the mark of its script.
pub fn chinese_members(bytes: &[u8]) -> Result<Vec<Member>, String> {
    unpack(bytes, chinese_name)
}

/// How a member's name is read from its bytes.
type Names = fn(&[u8]) -> Option<String>;

fn unpack(bytes: &[u8], names: Names) -> Result<Vec<Member>, String> {
    let work = || {
        let mut out = Vec::new();
        let mut budget = Budget { bytes: TOTAL_LIMIT, files: FILE_LIMIT };
        collect(bytes, "", 0, names, &mut budget, &mut out)?;
        Ok(out)
    };
    // Unpacking a large archive takes a while: the runtime moves its other work off this
    // thread meanwhile. Only a runtime with several threads can do that.
    let runtime = tokio::runtime::Handle::try_current();
    if runtime.is_ok_and(|r| r.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread) {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

/// What may still be unpacked of one archive.
struct Budget {
    bytes: u64,
    files: usize,
}

impl Budget {
    /// The size the next file may have.
    fn file_limit(&self) -> u64 {
        if self.files == 0 { 0 } else { self.bytes.min(MEMBER_LIMIT) }
    }

    /// Reads one file. `None` when it is larger than what may still be unpacked; what was read
    /// of it counts all the same.
    fn read(&mut self, from: impl Read) -> std::io::Result<Option<Vec<u8>>> {
        let limit = self.file_limit();
        let mut data = Vec::new();
        let read = from.take(limit + 1).read_to_end(&mut data);
        let fits = data.len() as u64 <= limit;
        self.bytes = self.bytes.saturating_sub(data.len() as u64);
        read?;
        if !fits {
            return Ok(None);
        }
        self.files = self.files.saturating_sub(1);
        Ok(Some(data))
    }
}

/// Whether a member is worth unpacking: a subtitle, or an archive that may hold some.
fn wanted(name: &str) -> bool {
    is_subtitle_name(name) || kind_of_name(name)
}

fn collect(
    bytes: &[u8],
    prefix: &str,
    depth: u8,
    names: Names,
    budget: &mut Budget,
    out: &mut Vec<Member>,
) -> Result<(), String> {
    let Some(kind) = kind(bytes) else {
        return Ok(());
    };
    let mut found: Vec<Member> = Vec::new();
    match kind {
        Kind::Zip => {
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
                .map_err(|e| format!("cannot open the ZIP archive: {e}"))?;
            for i in 0..zip.len() {
                let Ok(file) = zip.by_index(i) else { continue };
                if file.is_dir() {
                    continue;
                }
                let name = names(file.name_raw())
                    .unwrap_or_else(|| file.name().map(|n| n.to_string()).unwrap_or_default());
                if !wanted(&name) || file.size() > budget.file_limit() {
                    continue;
                }
                if let Ok(Some(data)) = budget.read(file) {
                    found.push(Member { name, data });
                }
            }
        }
        Kind::Rar => {
            let archive =
                rars::ArchiveReader::read(bytes).map_err(|e| format!("cannot open the RAR archive: {e}"))?;
            let mut chosen = Vec::new();
            let mut names_of = std::collections::HashMap::new();
            let mut declared = 0;
            for (index, member) in archive.members().enumerate() {
                let raw = member.meta.name_bytes();
                let name = names(raw).unwrap_or_else(|| member.meta.name_lossy());
                let size = member.meta.unpacked_size;
                if !member.meta.has_payload()
                    || !wanted(&name)
                    || size > budget.file_limit()
                    || size > budget.bytes - declared
                    || chosen.len() >= budget.files
                {
                    continue;
                }
                declared += size;
                chosen.push(index);
                names_of.insert(index, name);
            }
            if !chosen.is_empty() {
                let options = rars::ArchiveReadOptions::new()
                    .with_max_member_output_bytes(budget.file_limit())
                    .with_max_total_output_bytes(PASS_LIMIT)
                    .with_max_rar50_dictionary_bytes(DICTIONARY_LIMIT);
                let read = archive
                    .read_members_iter(&chosen, options)
                    .map_err(|e| format!("cannot read the RAR archive: {e}"))?;
                // A member that cannot be read (damaged, locked) does not hide the others.
                for (index, data) in read.flatten() {
                    let Some(name) = names_of.remove(&index) else { continue };
                    if let Ok(Some(data)) = budget.read(data.as_slice()) {
                        found.push(Member { name, data });
                    }
                }
            }
        }
        Kind::SevenZip => {
            let mut reader = sevenz_rust2::ArchiveReader::new_with_memory_limit(
                Cursor::new(bytes),
                sevenz_rust2::Password::empty(),
                (DICTIONARY_LIMIT / 1024) as usize,
            )
            .map_err(|e| format!("cannot open the 7-Zip archive: {e}"))?;
            let mut passed = 0u64;
            reader
                .for_each_entries_with_decision(|entry, read| {
                    use sevenz_rust2::EntryDecision;
                    if budget.files == 0 || budget.bytes == 0 {
                        return Ok(EntryDecision::Stop);
                    }
                    if entry.is_directory() {
                        return Ok(EntryDecision::Continue);
                    }
                    if wanted(entry.name()) && entry.size() <= budget.file_limit() {
                        if let Some(data) = budget.read(read)? {
                            found.push(Member { name: entry.name().to_string(), data });
                        }
                        return Ok(EntryDecision::Continue);
                    }
                    // Going on decodes what is left of this file.
                    passed = passed.saturating_add(entry.size());
                    Ok(if passed > PASS_LIMIT { EntryDecision::SkipBlock } else { EntryDecision::Continue })
                })
                .map_err(|e| format!("cannot read the 7-Zip archive: {e}"))?;
        }
        Kind::Gzip => {
            let data = budget
                .read(flate2::read::GzDecoder::new(bytes))
                .map_err(|e| format!("cannot unpack the gzip file: {e}"))?;
            if let Some(data) = data {
                found.push(Member { name: format!("{prefix}subtitle.srt"), data });
            }
        }
    }
    for member in found {
        let name = if prefix.is_empty() { member.name.clone() } else { format!("{prefix}/{}", member.name) };
        if depth < 2 && kind_of_name(&member.name) && self::kind(&member.data).is_some() {
            collect(&member.data, &name, depth + 1, names, budget, out)?;
        } else if is_subtitle_name(&member.name) {
            out.push(Member { name, data: member.data });
        }
    }
    Ok(())
}

/// A ZIP member's name as written: UTF-8 when it is, otherwise in the local code page of the
/// machine that made the archive (GBK, Big5, Shift_JIS, Windows code pages), as guessed.
fn zip_name(raw: &[u8]) -> Option<String> {
    if let Ok(name) = std::str::from_utf8(raw) {
        return Some(name.to_string());
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(raw, true);
    let (name, _, bad) = detector.guess(None, chardetng::Utf8Detection::Deny).decode(raw);
    (!bad).then(|| name.into_owned())
}

/// Characters the names of Chinese subtitle files are marked with.
const CHINESE_MARKS: &str = "简簡繁体體中英双雙语語字幕日第集季";

/// A name from a Chinese site. GBK and Big5 accept much of each other's bytes; the reading
/// with more of the usual marks is the right one, and GBK is the more common of the two.
fn chinese_name(raw: &[u8]) -> Option<String> {
    if let Ok(name) = std::str::from_utf8(raw) {
        return Some(name.to_string());
    }
    [encoding_rs::GB18030, encoding_rs::BIG5]
        .into_iter()
        .filter_map(|encoding| encoding.decode_without_bom_handling_and_without_replacement(raw))
        .map(|name| (name.chars().filter(|c| CHINESE_MARKS.contains(*c)).count(), name.into_owned()))
        .min_by_key(|(marks, _)| std::cmp::Reverse(*marks))
        .map(|(_, name)| name)
        .or_else(|| zip_name(raw))
}

fn kind_of_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".zip", ".rar", ".7z", ".gz"].iter().any(|e| lower.ends_with(e))
}

/// How alike two texts are, from 0 to 1 (as difflib's ratio measures it: twice the matched
/// characters over all characters).
pub fn similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let matched = matched_chars(&a, &b);
    2.0 * matched as f64 / (a.len() + b.len()) as f64
}

/// Ratcliff-Obershelp: the longest common run, then the same on both sides of it.
fn matched_chars(a: &[char], b: &[char]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let (mut best, mut best_a, mut best_b) = (0, 0, 0);
    let mut previous = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![0usize; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            if ca == cb {
                current[j + 1] = previous[j] + 1;
                if current[j + 1] > best {
                    best = current[j + 1];
                    best_a = i + 1 - best;
                    best_b = j + 1 - best;
                }
            }
        }
        previous = current;
    }
    if best == 0 {
        return 0;
    }
    best + matched_chars(&a[..best_a], &b[..best_b]) + matched_chars(&a[best_a + best..], &b[best_b + best..])
}

/// Picks the subtitle for the video from the archive's subtitle files: for a film the first
/// one, for an episode the one whose name carries its episode number or its title.
pub fn pick<'a>(members: &'a [Member], video: &Video, forced: bool) -> Option<&'a Member> {
    let usable: Vec<&Member> = members
        .iter()
        .filter(|m| {
            let stem = m.name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&m.name).to_lowercase();
            forced || !stem.ends_with("forced")
        })
        .filter(|m| !m.name.to_lowercase().ends_with(".txt") || members.len() == 1)
        .collect();
    if usable.len() <= 1 || video.is_movie() {
        return usable.into_iter().next();
    }
    let mut best: Option<(&Member, u8)> = None;
    for member in usable {
        let base = member.name.rsplit('/').next().unwrap_or(&member.name);
        let mut priority = 0;
        let guess = Guess::parse(ReleaseKind::Episode, base);
        if video.episode.is_some_and(|e| guess.episodes.contains(&e))
            && (guess.season.is_none() || guess.season == video.season)
        {
            priority = 2;
        }
        if let Some(title) = video.episode_title.as_deref().filter(|t| !t.is_empty()) {
            let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
            for part in stem.split(['-', '.', '_', '+']).map(str::trim).filter(|p| !p.is_empty()) {
                let ratio = similarity(&part.to_lowercase(), &title.to_lowercase());
                if ratio > 0.85 {
                    priority = priority.max(if title.len() > 4 && ratio >= 0.98 { 3 } else { 1 });
                }
            }
        }
        if priority > 0 && best.is_none_or(|(_, p)| priority > p) {
            best = Some((member, priority));
        }
    }
    best.map(|(m, _)| m)
}

/// The subtitle in the downloaded bytes: the bytes themselves, or the right file of the
/// archive they are.
pub fn subtitle_from(bytes: Vec<u8>, video: &Video, forced: bool) -> Result<Vec<u8>, String> {
    if kind(&bytes).is_none() {
        return Ok(bytes);
    }
    let members = members(&bytes)?;
    if members.is_empty() {
        return Err("the archive holds no subtitle".into());
    }
    pick(&members, video, forced)
        .map(|m| m.data.clone())
        .ok_or_else(|| "the archive holds no subtitle for this episode".to_string())
}
