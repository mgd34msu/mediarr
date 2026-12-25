//! Subtitles packed in archives, as providers hand them out: ZIP, RAR, 7-Zip and gzip. The
//! subtitle for the episode (or the film) is picked from what the archive holds, as Bazarr's
//! `get_subtitle_from_archive` picks it.

use std::io::{Cursor, Read};
use std::sync::LazyLock;

use mediarr_releases::ReleaseKind;
use regex::Regex;

use crate::format::SubFormat;
use crate::language::Language;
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

/// The one file a compressed download holds, read to its end; an error when that is more
/// than a subtitle can be.
pub(crate) fn unpack_whole(from: impl Read) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    from.take(MEMBER_LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MEMBER_LIMIT {
        return Err(std::io::Error::other(format!("it unpacks to more than {} MB", MEMBER_LIMIT >> 20)));
    }
    Ok(data)
}

pub fn is_subtitle_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or_default();
    SubFormat::from_extension(ext).is_some() || ext == "sub" || ext == "txt"
}

/// The names of all files a ZIP or RAR archive lists, whatever they are; none for another
/// kind.
pub(crate) fn file_names(bytes: &[u8]) -> Result<Vec<String>, String> {
    Ok(match kind(bytes) {
        Some(Kind::Zip) => {
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
                .map_err(|e| format!("cannot open the ZIP archive: {e}"))?;
            let mut names = Vec::new();
            for i in 0..zip.len() {
                let file = zip.by_index_raw(i).map_err(|e| format!("cannot read the ZIP archive: {e}"))?;
                if !file.is_dir() {
                    names.push(String::from_utf8_lossy(file.name_raw()).into_owned());
                }
            }
            names
        }
        Some(Kind::Rar) => rars::ArchiveReader::read(bytes)
            .map_err(|e| format!("cannot open the RAR archive: {e}"))?
            .members()
            .filter(|member| member.meta.has_payload())
            .map(|member| member.meta.name_lossy())
            .collect(),
        _ => Vec::new(),
    })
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

/// Whether a member is worth unpacking: a subtitle, or an archive that may hold some. The
/// `._` files and the `__MACOSX` folder a Mac adds to a ZIP carry the same names and no text.
fn wanted(name: &str) -> bool {
    let mac = name.split(['/', '\\']).any(|part| part == "__MACOSX")
        || name.rsplit(['/', '\\']).next().is_some_and(|base| base.starts_with("._"));
    !mac && (is_subtitle_name(name) || kind_of_name(name))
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
    // A Chinese character has three bytes in UTF-8. In a name without one, a word of other signs
    // alone can be a mark in another encoding: the bytes of 簡 in Big5 are those of `²`. In a
    // title that sign belongs to the word before it.
    let foreign = |word: &str| !word.is_empty() && !word.contains(|c: char| c.is_ascii());
    let sure = |name: &&str| {
        name.chars().any(|c| c.len_utf8() > 2) || !name.split(|c: char| !c.is_alphanumeric()).any(foreign)
    };
    if let Some(name) = std::str::from_utf8(raw).ok().filter(sure) {
        return Some(name.to_string());
    }
    [encoding_rs::UTF_8, encoding_rs::GB18030, encoding_rs::BIG5]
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

/// Whether a file name says it holds only the forced lines: `forced` at its end, with nothing
/// but the language and other marks after it.
fn says_forced(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(&base);
    words(stem).rev().find(|w| w.len() > 3 && *w != "default" && Language::parse(w).is_none())
        == Some("forced")
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.split([' ', '.', '_', '-', '[', ']', '(', ')']).filter(|w| !w.is_empty())
}

/// The season a word before `season` counts it as: `2nd`, `second`.
fn ordinal(word: &str) -> Option<i32> {
    const WORDS: [&str; 10] =
        ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];
    if let Some(at) = WORDS.iter().position(|w| *w == word) {
        return i32::try_from(at + 1).ok();
    }
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|end| word.strip_suffix(end))?;
    digits.parse().ok().filter(|_| digits.len() <= 2)
}

/// The season a file or folder name states by itself (`S2`, `Season 2`, `2nd Season`), when it
/// states one.
fn stated_season(name: &str) -> Option<i32> {
    let plain = name.to_lowercase().replace(['.', '_'], " ");
    let mut stated: Vec<i32> = Vec::new();
    // A number after a dash is the episode's, also when `season` stands before the dash.
    for part in plain.split(" - ") {
        let mut before = "";
        let mut after_word = false;
        for word in words(part) {
            let number = match word.strip_prefix("season").or_else(|| word.strip_prefix('s')) {
                Some("") => None,
                Some(rest) => Some(rest),
                None => after_word.then_some(word),
            };
            if let Some(n) = number.filter(|n| n.len() <= 2).and_then(|n| n.parse().ok()) {
                stated.push(n);
            }
            let counted = if word == "season" { ordinal(before) } else { None };
            stated.extend(counted);
            // What follows `2nd Season` or `The Final Season` is the episode.
            after_word =
                (word == "season" && counted.is_none() && !matches!(before, "final" | "last")) || word == "s";
            before = word;
        }
    }
    stated.dedup();
    match stated[..] {
        [season] => Some(season),
        _ => None,
    }
}

/// The episode's number after a season that is counted or the last one (`2nd Season - 05`,
/// `The Final Season 62`).
static AFTER_NAMED_SEASON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:[0-9](?:st|nd|rd|th)|first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth",
        r"|final|last)[ ._-]season[)\]]?[ ._-]+([0-9]{1,3})(?:v[0-9])?(?:$|[ ._()\[\]-])",
    ))
    .unwrap_or_else(|e| panic!("{e}"))
});
/// A file named by its number alone (`05`, `E05`, `Ep 05`), or ending in ` - 05` or in a number
/// after the season's (`S2 05`).
static BARE_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^| - |(?:^|[ ._-])s(?:eason)?[ ._-]?[0-9]{1,2}[ ._-]+)(?:e|ep|episode)?[ ._-]?([0-9]{1,4})(?:v[0-9])?(?:[ ._-](?:[a-z]{2,3}|sdh|forced))*$",
    )
    .unwrap_or_else(|e| panic!("{e}"))
});
/// An episode mark without a season's (`Show.E05`).
static EPISODE_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[ ._-])ep?[0-9]{1,4}(?:v[0-9])?(?:$|[ ._-])").unwrap_or_else(|e| panic!("{e}"))
});

/// The season a member's name or folder states, if one does, and its episode numbers.
fn numbering(name: &str) -> (Option<i32>, Vec<i32>) {
    let mut folders = name.rsplit(['/', '\\']);
    let base = folders.next().unwrap_or(name);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    let guess = Guess::parse(ReleaseKind::Episode, base);
    let own = stated_season(stem);
    // The release parser counts `E05` as the first season's.
    let mut parsed = guess.season.filter(|_| !EPISODE_ONLY.is_match(stem));
    let mut episodes = guess.episodes;
    let number_in = |form: &Regex| form.captures(stem).and_then(|c| c[1].parse().ok());
    if (episodes.is_empty() || guess.season.is_none())
        && let Some(n) = number_in(&AFTER_NAMED_SEASON)
    {
        // The release parser may take this number for the season's.
        parsed = None;
        if !episodes.contains(&n) {
            episodes = vec![n];
        }
    } else if episodes.is_empty() {
        episodes.extend(number_in(&BARE_NUMBER));
    }
    let season = parsed.or(own).or_else(|| folders.find_map(stated_season));
    (season, episodes)
}

/// The episode numbers a member's name states.
pub(crate) fn episode_numbers(name: &str) -> Vec<i32> {
    numbering(name).1
}

/// The file without a stated season that has this number, for a provider that knows under
/// which number an episode is filed.
pub fn numbered(members: &[Member], episode: i32, forced: bool) -> Option<&Member> {
    let mut fitting = members.iter().filter(|m| {
        let (season, episodes) = numbering(&m.name);
        season.is_none() && episodes.contains(&episode) && (forced || !says_forced(&m.name))
    });
    let first = fitting.next()?;
    if forced && !says_forced(&first.name) {
        return fitting.find(|m| says_forced(&m.name)).or(Some(first));
    }
    Some(first)
}

/// Picks the subtitle for the video from the archive's subtitle files: for a film the first
/// one, for an episode the one whose name carries its episode number or its title. When a
/// forced subtitle is wanted, only files that say they are forced are looked at, if any does.
pub fn pick<'a>(members: &'a [Member], video: &Video, forced: bool) -> Option<&'a Member> {
    let all: Vec<&Member> = members
        .iter()
        .filter(|m| forced || !says_forced(&m.name))
        .filter(|m| !m.name.to_lowercase().ends_with(".txt") || members.len() == 1)
        .collect();
    let marked: Vec<&Member> = all.iter().copied().filter(|m| forced && says_forced(&m.name)).collect();
    let usable = if marked.is_empty() { &all } else { &marked };
    if all.len() <= 1 || video.is_movie() {
        return usable.first().copied();
    }
    let numbers: Vec<(Option<i32>, Vec<i32>)> = usable.iter().map(|m| numbering(&m.name)).collect();
    let unstated =
        || numbers.iter().filter(|(season, _)| season.is_none()).flat_map(|(_, e)| e.iter().copied());
    // Numbers without a season count from the start of the season, or, as anime packs often
    // do, from the start of the series: then they pass the season's end or begin after the
    // episode's own number.
    let absolute = video.absolute_episode.filter(|_| {
        video.season_episodes.is_some_and(|count| unstated().max() > Some(count))
            || unstated().min() > video.episode
    });
    let unstated_number = absolute.or(video.episode);
    let mut best: Option<(&Member, u8)> = None;
    for (member, (season, episodes)) in usable.iter().zip(&numbers) {
        let base = member.name.rsplit('/').next().unwrap_or(&member.name);
        let mut priority = 0;
        let number = if season.is_none() { unstated_number } else { video.episode };
        if (season.is_none() || *season == video.season) && number.is_some_and(|n| episodes.contains(&n)) {
            // Of `Show - 01` and `Show S2 - 01`, the second is the one for season 2.
            priority = if season.is_some() { 3 } else { 2 };
        }
        if let Some(title) = video.episode_title.as_deref().filter(|t| !t.is_empty()) {
            let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
            for part in stem.split(['-', '.', '_', '+']).map(str::trim).filter(|p| !p.is_empty()) {
                let ratio = similarity(&part.to_lowercase(), &title.to_lowercase());
                if ratio > 0.85 {
                    priority = priority.max(if title.len() > 4 && ratio >= 0.98 { 4 } else { 1 });
                }
            }
        }
        if priority > 0 && best.is_none_or(|(_, p)| priority > p) {
            best = Some((member, priority));
        }
    }
    // A single forced file beside the episode's own subtitle need not carry a number.
    let lone = || match marked[..] {
        [only] if numbering(&only.name).1.is_empty() => Some(only),
        _ => None,
    };
    best.map(|(m, _)| m).or_else(lone)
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
