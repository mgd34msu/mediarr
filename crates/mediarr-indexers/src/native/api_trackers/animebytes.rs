//! AnimeBytes: anime, its music, games and printed media, through the site's scrape API. The
//! site has no release names, so titles are built from the series, its synonyms and the
//! properties of each torrent.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, cat, category_map, checkbox, expect_json, expect_ok, field, float, int,
    int32, json_body, password, text, textbox, torrent_info, utc_datetime, validate_torrent,
};
use crate::cardigann::filters::html_decode;
use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, cleanup};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "AnimeBytes", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("anime[tv_series]", 5070, Some("TV Series")),
        ("anime[tv_special]", 5070, Some("TV Special")),
        ("anime[ova]", 5070, Some("OVA")),
        ("anime[ona]", 5070, Some("ONA")),
        ("anime[dvd_special]", 5070, Some("DVD Special")),
        ("anime[bd_special]", 5070, Some("BD Special")),
        ("anime[movie]", 2000, Some("Movie")),
        ("audio", 3000, Some("Music")),
        ("gamec[game]", 1000, Some("Game")),
        ("gamec[game]", 4050, Some("Game")),
        ("gamec[visual_novel]", 1000, Some("Game Visual Novel")),
        ("gamec[visual_novel]", 4050, Some("Game Visual Novel")),
        ("printedtype[manga]", 7030, Some("Manga")),
        ("printedtype[oneshot]", 7030, Some("Oneshot")),
        ("printedtype[anthology]", 7030, Some("Anthology")),
        ("printedtype[manhwa]", 7030, Some("Manhwa")),
        ("printedtype[light_novel]", 7030, Some("Light Novel")),
        ("printedtype[artbook]", 7030, Some("Artbook")),
    ]);
    torrent_info(
        "AnimeBytes",
        "AnimeBytes (AB) is the largest private torrent tracker that specialises in anime and anime-related content.",
        Privacy::Private,
        &["https://animebytes.tv/"],
        &[],
        Modes {
            tv: &[P::Q, P::Season, P::Ep],
            movie: &[P::Q],
            music: &[P::Q, P::Artist, P::Album, P::Year],
            book: &[P::Q],
        },
        categories,
    )
}

fn fields() -> Vec<SchemaField> {
    vec![
        textbox("username", "Username", "Site Username"),
        password("passkey", "Passkey", "Site Passkey"),
        checkbox("freeleechOnly", "Freeleech Only", false, "Search freeleech torrents only"),
        checkbox("excludeRaw", "Exclude RAW", false, "Exclude RAW torrents from results"),
        checkbox("excludeHentai", "Exclude Hentai", false, "Exclude Hentai torrents from results"),
        checkbox(
            "searchByYear",
            "Search By Year",
            false,
            "Makes Prowlarr to search by year as a different argument in the request.",
        ),
        checkbox(
            "enableSonarrCompatibility",
            "Enable Sonarr Compatibility",
            true,
            "Makes Prowlarr try to add Season information into Release names, without this Sonarr can't match any Seasons, but it has a lot of false positives as well",
        ),
        checkbox(
            "useFilenameForSingleEpisodes",
            "Use Filenames for Single Episodes",
            true,
            "Add a release using the actual filename, this currently only works for single episode releases",
        ),
        checkbox(
            "addJapaneseTitle",
            "Add Japanese title as a synonym",
            true,
            "Makes Prowlarr add Japanese titles as synonyms, i.e kanji/hiragana/katakana.",
        ),
        checkbox(
            "addRomajiTitle",
            "Add Romaji title as a synonym",
            true,
            "Makes Prowlarr add Romaji title as a synonym, i.e \"Shingeki no Kyojin\" with Attack on Titan",
        ),
        checkbox(
            "addAlternativeTitle",
            "Add alternative title as a synonym",
            true,
            "Makes Prowlarr add alternative title as a synonym, i.e \"AoT\" with Attack on Titan, but also \"Attack on Titan Season 4\" Instead of \"Attack on Titan: The Final Season\"",
        ),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let mut out = crate::native::required(settings, &[("username", "Username")]);
    match settings.opt_text("passkey") {
        None => out.push(("passkey".into(), "Passkey is required".into())),
        Some(p) if ![32, 48, 56].contains(&p.chars().count()) => {
            out.push(("passkey".into(), "Passkey length must be 32, 48 or 56".into()))
        }
        Some(_) => {}
    }
    out
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(AnimeBytes {
        info: info(),
        username: settings.text("username"),
        passkey: settings.text("passkey"),
        freeleech_only: settings.bool("freeleechOnly"),
        exclude_raw: settings.bool("excludeRaw"),
        exclude_hentai: settings.bool("excludeHentai"),
        search_by_year: settings.bool("searchByYear"),
        sonarr_compatibility: settings.bool_or("enableSonarrCompatibility", true),
        filename_for_single_episodes: settings.bool_or("useFilenameForSingleEpisodes", true),
        add_japanese_title: settings.bool_or("addJapaneseTitle", true),
        add_romaji_title: settings.bool_or("addRomajiTitle", true),
        add_alternative_title: settings.bool_or("addAlternativeTitle", true),
        base_url: settings.base_url,
    }))
}

/// The AnimeBytes indexer.
pub struct AnimeBytes {
    info: IndexerInfo,
    base_url: String,
    username: String,
    passkey: String,
    freeleech_only: bool,
    exclude_raw: bool,
    exclude_hentai: bool,
    search_by_year: bool,
    sonarr_compatibility: bool,
    filename_for_single_episodes: bool,
    add_japanese_title: bool,
    add_romaji_title: bool,
    add_alternative_title: bool,
}

impl std::fmt::Debug for AnimeBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnimeBytes")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{e}"))
}

/// The term without an episode number at its end, which the site cannot search for.
fn clean_search_term(term: &str) -> String {
    static EPISODE_X: LazyLock<Regex> = LazyLock::new(|| regex(r"\W(\dx)?\d?\d$"));
    static EPISODE_S: LazyLock<Regex> = LazyLock::new(|| regex(r"\W(S\d\d?E)?\d?\d$"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"\W\d+$"));
    static THE_MOVIE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bThe Movie$"));
    let term = EPISODE_X.replace(term, "");
    let term = EPISODE_S.replace(&term, "");
    let term = NUMBER.replace(&term, "");
    THE_MOVIE.replace(term.trim(), "").trim().to_string()
}

fn year_from_term(term: &str) -> Option<i32> {
    static YEAR: LazyLock<Regex> = LazyLock::new(|| regex(r"\b((?:19|20)\d{2})$"));
    if term.trim().is_empty() {
        return None;
    }
    YEAR.captures(term).and_then(|c| crate::parse_util::coerce_int(&c[1]))
}

/// The season a series title names: `2nd Season`, `Season 2`, `II`, `S2` or a final digit.
fn season_from_titles(titles: &[String]) -> Option<i32> {
    static ADVANCED: LazyLock<Regex> =
        LazyLock::new(|| regex(r"(?i)\b(?:(\d+)(?:st|nd|rd|th) Season|Season (\d+))\b"));
    static CHARACTERS: LazyLock<Regex> = LazyLock::new(|| regex(r"(I{2,})$"));
    static NUMBER: LazyLock<FancyRegex> = LazyLock::new(|| {
        FancyRegex::new(r"\b(?<!Part[- ._])(?<!No\.[- ._])(?<!\d[/])(?<!\#)(?:S)?([2-9])$")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    for title in titles {
        if let Some(c) = ADVANCED.captures(title) {
            let season = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
            return crate::parse_util::coerce_int(season);
        }
        if let Some(c) = CHARACTERS.captures(title) {
            return i32::try_from(c[1].len()).ok();
        }
        if let Ok(Some(c)) = NUMBER.captures(title)
            && let Some(m) = c.get(1)
        {
            return crate::parse_util::coerce_int(m.as_str());
        }
    }
    None
}

/// Splits at any of the separators, as .NET's `String.Split(string[])`.
fn split_any<'a>(s: &'a str, separators: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let (mut start, mut i) = (0usize, 0usize);
    while i < s.len() {
        if let Some(sep) = separators.iter().find(|sep| s[i..].starts_with(**sep)) {
            out.push(&s[start..i]);
            i += sep.len();
            start = i;
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push(&s[start..]);
    out
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn push_unique_ignore_case(list: &mut Vec<String>, value: String) {
    if !list.iter().any(|v| v.to_lowercase() == value.to_lowercase()) {
        list.push(value);
    }
}

/// The extension of a file name with its dot, as `Path.GetExtension`.
fn extension(name: &str) -> &str {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match file.rfind('.') {
        Some(i) if i + 1 < file.len() => &file[i..],
        _ => "",
    }
}

const EXCLUDED_EXTENSIONS: &[&str] = &[
    ".mka", ".mds", ".md5", ".nfo", ".sfv", ".ass", ".mks", ".srt", ".ssa", ".sup", ".jpeg", ".jpg", ".png",
    ".otf", ".ttf",
];
const REMUX_RESOLUTIONS: &[&str] = &["1080i", "1080p", "2160p", "4K"];
const RELEASE_GROUP_PROPERTIES: &[&str] = &["Softsubs", "Hardsubs", "RAW", "Translated"];

/// The MD5 of the text's ASCII bytes in upper-case hex, as Prowlarr's `HashUtil.CalculateMd5`.
fn md5_hex(text: &str) -> String {
    let bytes: Vec<u8> = text
        .chars()
        .flat_map(|c| std::iter::repeat_n(if c.is_ascii() { c as u8 } else { b'?' }, c.len_utf16()))
        .collect();
    md5(&bytes).iter().map(|b| format!("{b:02X}")).collect()
}

fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15,
        21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76a_a478,
        0xe8c7_b756,
        0x2420_70db,
        0xc1bd_ceee,
        0xf57c_0faf,
        0x4787_c62a,
        0xa830_4613,
        0xfd46_9501,
        0x6980_98d8,
        0x8b44_f7af,
        0xffff_5bb1,
        0x895c_d7be,
        0x6b90_1122,
        0xfd98_7193,
        0xa679_438e,
        0x49b4_0821,
        0xf61e_2562,
        0xc040_b340,
        0x265e_5a51,
        0xe9b6_c7aa,
        0xd62f_105d,
        0x0244_1453,
        0xd8a1_e681,
        0xe7d3_fbc8,
        0x21e1_cde6,
        0xc337_07d6,
        0xf4d5_0d87,
        0x455a_14ed,
        0xa9e3_e905,
        0xfcef_a3f8,
        0x676f_02d9,
        0x8d2a_4c8a,
        0xfffa_3942,
        0x8771_f681,
        0x6d9d_6122,
        0xfde5_380c,
        0xa4be_ea44,
        0x4bde_cfa9,
        0xf6bb_4b60,
        0xbebf_bc70,
        0x289b_7ec6,
        0xeaa1_27fa,
        0xd4ef_3085,
        0x0488_1d05,
        0xd9d4_d039,
        0xe6db_99e5,
        0x1fa2_7cf8,
        0xc4ac_5665,
        0xf429_2244,
        0x432a_ff97,
        0xab94_23a7,
        0xfc93_a039,
        0x655b_59c3,
        0x8f0c_cc92,
        0xffef_f47d,
        0x8584_5dd1,
        0x6fa8_7e4f,
        0xfe2c_e6e0,
        0xa301_4314,
        0x4e08_11a1,
        0xf753_7e82,
        0xbd3a_f235,
        0x2ad7_d2bb,
        0xeb86_d391,
    ];
    let mut message = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xefcd_ab89u32, 0x98ba_dcfeu32, 0x1032_5476u32);
    for chunk in message.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            m[i] = u32::from_le_bytes(*word);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..].copy_from_slice(&d0.to_le_bytes());
    out
}

/// What is shared by the releases of one torrent.
struct TorrentFacts<'a> {
    details: &'a str,
    link: &'a str,
    year: Option<i32>,
    description: Option<&'a str>,
    publish_date: DateTime<Utc>,
    categories: &'a [Category],
    size: i64,
    seeders: i32,
    leechers: i32,
    grabs: i32,
    files: i32,
    down: f64,
    up: f64,
    minimum_seed_time: i64,
}

impl TorrentFacts<'_> {
    fn release(&self, title: String, name_for_guid: &str) -> Release {
        Release {
            guid: Some(format!("{}?nh={}", self.details, md5_hex(name_for_guid))),
            title: Some(title),
            description: self.description.map(str::to_string),
            size: Some(self.size),
            download_url: Some(self.link.to_string()),
            info_url: Some(self.details.to_string()),
            publish_date: Some(self.publish_date),
            grabs: Some(self.grabs),
            files: Some(self.files),
            seeders: Some(self.seeders),
            peers: Some(self.seeders + self.leechers),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(self.minimum_seed_time),
            download_volume_factor: Some(self.down),
            upload_volume_factor: Some(self.up),
            year: self.year.unwrap_or(0),
            categories: self.categories.to_vec(),
            ..Release::default()
        }
    }
}

impl AnimeBytes {
    fn synonyms(&self, group: &Value) -> Vec<String> {
        let mut main_title = text(group, "FullName").map(|t| html_decode(&t)).unwrap_or_default();
        if let Some(series) = text(group, "SeriesName").filter(|s| !s.trim().is_empty()) {
            main_title = series;
        }
        let mut synonyms = vec![main_title];
        if let Some(map) = field(group, "SynonymnsV2").and_then(Value::as_object) {
            let entry = |name: &str| map.get(name).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
            if self.add_japanese_title
                && let Some(japanese) = entry("Japanese")
            {
                push_unique_ignore_case(&mut synonyms, japanese.trim().to_string());
            }
            if self.add_romaji_title
                && let Some(romaji) = entry("Romaji")
            {
                push_unique_ignore_case(&mut synonyms, romaji.trim().to_string());
            }
            if self.add_alternative_title
                && let Some(alternative) = entry("Alternative")
            {
                for part in alternative.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    push_unique_ignore_case(&mut synonyms, part.to_string());
                }
            }
        }
        synonyms
    }

    fn parse_group(&self, group: &Value, out: &mut Vec<Release>) -> Result<(), IndexerError> {
        static SIMPLE_SEASON: LazyLock<Regex> = LazyLock::new(|| regex(r"\bSeason (\d+)\b"));
        static EPISODE: LazyLock<Regex> = LazyLock::new(|| regex(r"\bEpisode (\d+)\b"));
        static H265: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b(H\.?265)\b"));
        static H264: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b(H\.?264)\b"));

        let category_name = text(group, "CategoryName").unwrap_or_default();
        let description = text(group, "Description");
        let year = int32(group, "Year");
        let group_name = text(group, "GroupName").unwrap_or_default();
        let synonyms = self.synonyms(group);
        let mut categories: Vec<Category> = Vec::new();

        let torrents = field(group, "Torrents").and_then(Value::as_array).cloned().unwrap_or_default();
        for torrent in &torrents {
            let down = float(torrent, "RawDownMultiplier").unwrap_or(0.0);
            let up = float(torrent, "RawUpMultiplier").unwrap_or(0.0);
            if self.freeleech_only && down != 0.0 {
                continue;
            }
            let id = int(torrent, "ID").unwrap_or(0);
            let link = text(torrent, "Link").unwrap_or_default();
            let upload_time = text(torrent, "UploadTime").unwrap_or_default();
            let publish_date = utc_datetime(&upload_time).ok_or_else(|| {
                IndexerError::Parse(format!("{upload_time:?} is not a date of the form yyyy-MM-dd HH:mm:ss"))
            })?;
            let details = format!("{}torrent/{id}/group", self.base_url);
            let size = int(torrent, "Size").unwrap_or(0);
            let minimum_seed_time = 259_200 + (size / (1024 * 1024 * 1024)) * 18_000;
            let file_names: Vec<String> = field(torrent, "FileList")
                .and_then(Value::as_array)
                .map(|files| files.iter().map(|f| text(f, "filename").unwrap_or_default()).collect())
                .unwrap_or_default();

            let property = html_decode(&text(torrent, "Property").unwrap_or_default());
            let mut properties: Vec<String> = Vec::new();
            for p in
                split_any(&property, &[" | ", " / "]).into_iter().map(str::trim).filter(|p| !p.is_empty())
            {
                if p.to_lowercase().contains("freeleech") {
                    continue;
                }
                push_unique(&mut properties, p.to_string());
            }
            if properties.iter().any(|p| p.starts_with("M2TS")) {
                push_unique(&mut properties, "BR-DISK".to_string());
            }
            let is_bluray_disk =
                properties.iter().any(|p| p == "RAW" || p.starts_with("M2TS") || p.starts_with("ISO"));
            if self.exclude_raw && is_bluray_disk {
                continue;
            }
            let has_remux_file = file_names.iter().any(|f| f.to_lowercase().contains("remux"));
            let mut mapped: Vec<String> = Vec::new();
            for p in properties {
                let mut p = p;
                if is_bluray_disk {
                    p = H265.replace_all(&p, "HEVC").into_owned();
                    p = H264.replace_all(&p, "AVC").into_owned();
                }
                if has_remux_file && REMUX_RESOLUTIONS.iter().any(|r| r.eq_ignore_ascii_case(&p)) {
                    p.push_str(" Remux");
                }
                push_unique(&mut mapped, p);
            }
            let properties = mapped;

            let mut season: Option<i32> = None;
            let mut episode: Option<i32> = None;
            let mut release_info = if self.sonarr_compatibility && category_name == "Anime" {
                "S01".to_string()
            } else {
                String::new()
            };
            let edition_title = field(torrent, "EditionData")
                .and_then(|e| text(e, "EditionTitle"))
                .filter(|t| !t.trim().is_empty());
            if let Some(edition_title) = edition_title {
                release_info = html_decode(&edition_title);
                if self.sonarr_compatibility
                    && let Some(c) = SIMPLE_SEASON.captures(&release_info)
                {
                    season = crate::parse_util::coerce_int(&c[1]);
                }
                if let Some(c) = EPISODE.captures(&release_info) {
                    episode = crate::parse_util::coerce_int(&c[1]);
                }
            }
            if self.sonarr_compatibility && category_name == "Anime" && season.is_none() {
                season = season_from_titles(&synonyms);
            }
            if let Some(e) = episode.filter(|e| *e > 0)
                && season.is_none()
            {
                release_info = format!(" - {e:02}");
            } else if let Some(s) = season.filter(|s| *s > 0 && self.sonarr_compatibility) {
                release_info = format!("S{s:02}");
                if let Some(e) = episode.filter(|e| *e > 0) {
                    release_info.push_str(&format!("E{e:02} - {e:02}"));
                }
            }
            let release_info = release_info.trim().to_string();

            // Specials confuse the matching of the applications; they are left out.
            if matches!(group_name.as_str(), "TV Special" | "DVD Special" | "BD Special") {
                continue;
            }
            if matches!(group_name.as_str(), "TV Series" | "OVA" | "ONA") {
                categories = vec![cat(5070)];
            }
            if matches!(group_name.as_str(), "Movie" | "Live Action Movie") {
                categories = vec![cat(2000)];
            }
            if matches!(
                category_name.as_str(),
                "Manga" | "Oneshot" | "Anthology" | "Manhwa" | "Manhua" | "Light Novel" | "Novel" | "Artbook"
            ) {
                categories = vec![cat(7030)];
            }
            let has = |name: &str| properties.iter().any(|p| p == name);
            if matches!(category_name.as_str(), "Game" | "Visual Novel") {
                if has("PSP") {
                    categories = vec![cat(1000), cat(1020)];
                }
                if has("PS3") {
                    categories = vec![cat(1000), cat(1080)];
                }
                if has("PS Vita") {
                    categories = vec![cat(1000), cat(1120)];
                }
                if has("3DS") {
                    categories = vec![cat(1000), cat(1110)];
                }
                if has("NDS") {
                    categories = vec![cat(1000), cat(1010)];
                }
                if ["PSX", "PS2", "SNES", "NES", "GBA", "Switch", "N64"].iter().any(|p| has(p)) {
                    categories = vec![cat(1000), cat(1090)];
                }
                if has("PC") {
                    categories = vec![cat(4050)];
                }
            }
            if matches!(
                category_name.as_str(),
                "Single"
                    | "EP"
                    | "Album"
                    | "Compilation"
                    | "Soundtrack"
                    | "Remix CD"
                    | "PV"
                    | "Live Album"
                    | "Image CD"
                    | "Drama CD"
                    | "Vocal CD"
            ) {
                categories = if properties.iter().any(|p| p.contains("Lossless")) {
                    vec![cat(3000), cat(3040)]
                } else if properties.iter().any(|p| p.contains("MP3")) {
                    vec![cat(3000), cat(3010)]
                } else {
                    vec![cat(3000), cat(3050)]
                };
            }

            // The site has no release names; one is made from the properties.
            let release_group = properties
                .iter()
                .rev()
                .find(|p| {
                    let lower = p.to_lowercase();
                    RELEASE_GROUP_PROPERTIES.iter().any(|g| lower.starts_with(&g.to_lowercase()))
                        && p.contains('(')
                        && p.contains(')')
                })
                .and_then(|p| {
                    let start = p.find('(')?;
                    let end = p.find(')')?;
                    (end > start).then(|| format!("[{}] ", &p[start + 1..end]))
                })
                .unwrap_or_default();
            let info_string: String = properties.iter().map(|p| format!("[{p}]")).collect();

            let facts = TorrentFacts {
                details: &details,
                link: &link,
                year,
                description: description.as_deref(),
                publish_date,
                categories: &categories,
                size,
                seeders: int32(torrent, "Seeders").unwrap_or(0),
                leechers: int32(torrent, "Leechers").unwrap_or(0),
                grabs: int32(torrent, "Snatched").unwrap_or(0),
                files: int32(torrent, "FileCount").unwrap_or(0),
                down,
                up,
                minimum_seed_time,
            };

            if self.filename_for_single_episodes {
                let mut files: Vec<&String> = file_names.iter().collect();
                if files.len() > 1 {
                    files.retain(|f| {
                        let ext = extension(f);
                        !EXCLUDED_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(ext))
                    });
                }
                if let [file] = files.as_slice() {
                    out.push(facts.release((*file).clone(), file));
                }
            }

            let year_text = year.map(|y| y.to_string()).unwrap_or_default();
            let use_year_in_title =
                year.is_some_and(|y| y > 0) && file_names.iter().any(|f| f.contains(&year_text));
            let movie = matches!(group_name.as_str(), "Movie" | "Live Action Movie");
            for title in &synonyms {
                let release_title = if movie {
                    format!("{release_group}{title} {year_text} {info_string}")
                } else {
                    let year_part = if use_year_in_title { format!(" {year_text}") } else { String::new() };
                    format!("{release_group}{title}{year_part} {release_info} {info_string}")
                };
                out.push(facts.release(release_title.trim().to_string(), title));
            }
        }
        Ok(())
    }
}

#[async_trait]
impl Indexer for AnimeBytes {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> std::time::Duration {
        std::time::Duration::from_secs(4)
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let search_type = if query.kind == SearchType::Music { "music" } else { "anime" };
        let term = query.sanitized_term().trim().to_string();
        let search_term = clean_search_term(&term);

        let mut params = Params::new();
        params.set("username", &self.username);
        params.set("torrent_pass", &self.passkey);
        params.set("sort", "grouptime");
        params.set("way", "desc");
        params.set("type", search_type);
        params.set("searchstr", &search_term);
        params.set("limit", if search_term.trim().is_empty() { "20" } else { "50" });

        if self.search_by_year
            && search_type == "anime"
            && let Some(year) = year_from_term(&term).filter(|y| *y > 0)
        {
            params.set("year", year.to_string());
        }
        if search_type == "music" {
            if let Some(artist) = query.artist.as_deref().filter(|a| !a.trim().is_empty() && *a != "VA") {
                params.set("artistnames", artist);
            }
            if let Some(album) = query.album.as_deref().filter(|a| !a.trim().is_empty()) {
                params.set("groupname", album);
            }
            if let Some(year) = query.year.filter(|y| *y > 0) {
                params.set("year", year.to_string());
            }
        }

        let mut categories = self.info.categories.to_tracker(&query.categories, false);
        if !categories.is_empty() && query.kind == SearchType::Tv && query.season.is_some_and(|s| s > 0) {
            // A search for a season other than the specials leaves the specials out.
            categories.retain(|c| {
                !matches!(
                    c.as_str(),
                    "anime[tv_special]" | "anime[ova]" | "anime[dvd_special]" | "anime[bd_special]"
                )
            });
        }
        for category in &categories {
            params.set(category, "1");
        }
        if self.freeleech_only {
            params.set("freeleech", "1");
        }
        if self.exclude_hentai && search_type == "anime" {
            params.set("hentai", "0");
        }

        let url = format!("{}/scrape.php?{}", self.base_url.trim_end_matches('/'), params.query());
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_JSON))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        expect_ok(response)?;
        expect_json(response)?;
        let json = json_body(response)?;
        if let Some(error) = text(&json, "Error").filter(|e| !e.trim().is_empty()) {
            return Err(IndexerError::Parse(format!("Unexpected response from indexer request: {error}")));
        }
        let mut releases = Vec::new();
        if int(&json, "Matches").unwrap_or(0) == 0 {
            return Ok(releases);
        }
        if let Some(groups) = field(&json, "Groups").and_then(Value::as_array) {
            for group in groups {
                self.parse_group(group, &mut releases)?;
            }
        }
        releases.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        let clean = cleanup(self.info.protocol, releases);
        if !query.is_rss() {
            return clean;
        }
        // The feed keeps the last day's releases, and at least twenty.
        let cutoff = Utc::now() - Duration::days(1);
        clean
            .into_iter()
            .enumerate()
            .filter(|(i, r)| r.publish_date.is_some_and(|d| d > cutoff) || *i < 20)
            .map(|(_, r)| r)
            .collect()
    }
}
