//! Subtitles packed in archives, as providers hand them out: ZIP, RAR, 7-Zip and gzip. The
//! subtitle for the episode (or the film) is picked from what the archive holds, as Bazarr's
//! `get_subtitle_from_archive` picks it.

use std::io::{Cursor, Read};

use mediarr_releases::ReleaseKind;

use crate::format::SubFormat;
use crate::video::{Guess, Video};

/// The most an archive member may unpack to.
const MEMBER_LIMIT: u64 = 64 * 1024 * 1024;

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

/// The subtitle files in the archive. Nested archives are opened as well.
pub fn members(bytes: &[u8]) -> Result<Vec<Member>, String> {
    let mut out = Vec::new();
    collect(bytes, "", 0, &mut out)?;
    Ok(out)
}

fn collect(bytes: &[u8], prefix: &str, depth: u8, out: &mut Vec<Member>) -> Result<(), String> {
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
                let name = zip_name(file.name_raw())
                    .unwrap_or_else(|| file.name().map(|n| n.to_string()).unwrap_or_default());
                let mut data = Vec::new();
                if file.take(MEMBER_LIMIT).read_to_end(&mut data).is_ok() {
                    found.push(Member { name, data });
                }
            }
        }
        Kind::Rar => {
            let archive =
                rars::ArchiveReader::read(bytes).map_err(|e| format!("cannot open the RAR archive: {e}"))?;
            for (index, member) in archive.members().enumerate() {
                if member.meta.is_directory {
                    continue;
                }
                if let Ok(Some(data)) = archive.read_member_at(index, None) {
                    found.push(Member { name: member.meta.name_lossy(), data });
                }
            }
        }
        Kind::SevenZip => {
            let mut reader =
                sevenz_rust2::ArchiveReader::new(Cursor::new(bytes), sevenz_rust2::Password::empty())
                    .map_err(|e| format!("cannot open the 7-Zip archive: {e}"))?;
            reader
                .for_each_entries(|entry, read| {
                    if !entry.is_directory() {
                        let mut data = Vec::new();
                        read.take(MEMBER_LIMIT).read_to_end(&mut data)?;
                        found.push(Member { name: entry.name().to_string(), data });
                    }
                    Ok(true)
                })
                .map_err(|e| format!("cannot read the 7-Zip archive: {e}"))?;
        }
        Kind::Gzip => {
            let mut data = Vec::new();
            flate2::read::GzDecoder::new(bytes)
                .take(MEMBER_LIMIT)
                .read_to_end(&mut data)
                .map_err(|e| format!("cannot unpack the gzip file: {e}"))?;
            found.push(Member { name: format!("{prefix}subtitle.srt"), data });
        }
    }
    for member in found {
        let name = if prefix.is_empty() { member.name.clone() } else { format!("{prefix}/{}", member.name) };
        if depth < 2 && kind_of_name(&member.name) && self::kind(&member.data).is_some() {
            collect(&member.data, &name, depth + 1, out)?;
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
