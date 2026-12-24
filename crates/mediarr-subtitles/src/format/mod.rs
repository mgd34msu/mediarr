//! Subtitle files: reading and writing SubRip, (Advanced) SubStation Alpha, WebVTT, MicroDVD,
//! MPL2 and TMP, as pysubs2 does for Bazarr.
//!
//! A file is read into a [`SubDoc`]: a list of [`Event`]s with times in milliseconds and text
//! in one form whatever the format, with lines separated by `\n`, ASS override blocks kept
//! as `{...}` and SubRip and WebVTT markup turned into override tags. Writing turns it back.

pub mod encoding;

use std::borrow::Cow;
use std::fmt::Write as _;

use regex::Regex;
use std::sync::LazyLock;

/// The formats subtitles are read and written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = SubtitleFormat)]
pub enum SubFormat {
    Srt,
    Ass,
    Ssa,
    Vtt,
    /// MicroDVD (`.sub` with frame numbers).
    Microdvd,
    Mpl2,
    Tmp,
}

impl SubFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Ass => "ass",
            Self::Ssa => "ssa",
            Self::Vtt => "vtt",
            Self::Microdvd => "sub",
            Self::Mpl2 => "txt",
            Self::Tmp => "txt",
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "ass" => Some(Self::Ass),
            "ssa" => Some(Self::Ssa),
            "vtt" => Some(Self::Vtt),
            "sub" => Some(Self::Microdvd),
            _ => None,
        }
    }

    /// The extensions of subtitle files found beside videos.
    pub const FILE_EXTENSIONS: &'static [&'static str] =
        &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "txt", "mpl", "usf"];

    /// Recognises the format from the text.
    pub fn detect(text: &str) -> Option<Self> {
        let head: String = text.trim_start_matches('\u{feff}').trim_start().chars().take(4000).collect();
        if head.starts_with("WEBVTT") {
            return Some(Self::Vtt);
        }
        if head.contains("[Script Info]") || head.contains("[V4+ Styles]") || head.contains("[Events]") {
            return Some(
                if head.contains("[V4 Styles]")
                    || head.contains("ScriptType: v4.00\n") && !head.contains("v4.00+")
                {
                    Self::Ssa
                } else {
                    Self::Ass
                },
            );
        }
        if SRT_TIME.is_match(&head) {
            return Some(Self::Srt);
        }
        if MICRODVD_LINE.is_match(head.lines().next().unwrap_or_default()) {
            return Some(Self::Microdvd);
        }
        if MPL2_LINE.is_match(head.lines().next().unwrap_or_default()) {
            return Some(Self::Mpl2);
        }
        if TMP_LINE.is_match(head.lines().next().unwrap_or_default()) {
            return Some(Self::Tmp);
        }
        None
    }
}

/// One subtitle: when it shows, what it says, and the ASS fields it carries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    pub start: i64,
    pub end: i64,
    /// Lines separated by `\n`; markup as ASS override blocks.
    pub text: String,
    pub style: String,
    pub name: String,
    pub layer: i32,
    pub margin_l: i32,
    pub margin_r: i32,
    pub margin_v: i32,
    pub effect: String,
    pub comment: bool,
}

impl Event {
    /// The text without any markup.
    pub fn plain_text(&self) -> String {
        strip_tags(&self.text)
    }

    pub fn is_empty(&self) -> bool {
        self.plain_text().trim().is_empty()
    }
}

/// A subtitle file, read.
#[derive(Debug, Clone, PartialEq)]
pub struct SubDoc {
    pub format: SubFormat,
    /// `[Script Info]` lines of an ASS or SSA file, in order.
    pub info: Vec<(String, String)>,
    /// The styles section of an ASS or SSA file, as it was.
    pub styles: String,
    /// Sections after the events (fonts, graphics), as they were.
    pub extra: String,
    pub events: Vec<Event>,
    /// Frames per second, for frame-based formats.
    pub fps: f64,
}

/// A digit in a time: subtitles in Arabic or Persian are also timed with their own digits.
macro_rules! digit {
    () => {
        "[0-9\u{660}-\u{669}\u{6f0}-\u{6f9}\u{ff10}-\u{ff19}]"
    };
}

static SRT_TIME: LazyLock<Regex> = LazyLock::new(|| {
    let time = concat!(
        "(",
        digit!(),
        "{1,3}):(",
        digit!(),
        "{1,2}):(",
        digit!(),
        "{1,2})[,.:](",
        digit!(),
        "{1,3})"
    );
    Regex::new(&format!(r"{time}\s*-->\s*{time}")).unwrap_or_else(|e| panic!("{e}"))
});
static VTT_TIME: LazyLock<Regex> = LazyLock::new(|| {
    let time = concat!(
        "(?:(",
        digit!(),
        "{1,3}):)?(",
        digit!(),
        "{1,2}):(",
        digit!(),
        "{1,2})[.,](",
        digit!(),
        "{1,3})"
    );
    Regex::new(&format!(r"{time}\s*-->\s*{time}")).unwrap_or_else(|e| panic!("{e}"))
});
static MICRODVD_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\{([0-9]+)\}\{([0-9]*)\}(.*)$").unwrap_or_else(|e| panic!("{e}")));
static MPL2_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([0-9]+)\]\[([0-9]*)\](.*)$").unwrap_or_else(|e| panic!("{e}")));
static TMP_LINE: LazyLock<Regex> = LazyLock::new(|| {
    let time = concat!("^(", digit!(), "{1,2}):(", digit!(), "{2}):(", digit!(), "{2})[:=](.*)$");
    Regex::new(time).unwrap_or_else(|e| panic!("{e}"))
});
static HTML_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)</?([a-z]+)(?:[^>]*)>").unwrap_or_else(|e| panic!("{e}")));
static ASS_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[^}]*\}").unwrap_or_else(|e| panic!("{e}")));
static FONT_COLOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<font[^>]*color\s*=\s*["']?#?([0-9a-f]{6}|[a-z]+)["']?[^>]*>"#)
        .unwrap_or_else(|e| panic!("{e}"))
});

/// The switch into ASS drawing mode (`\p1`) and out of it (`\p0`).
static DRAWING_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\p([0-9]+)").unwrap_or_else(|e| panic!("{e}")));
/// Where a subtitle stands on the screen.
static POSITION_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(?:an?[0-9]{1,2}|pos\([^)]*\))").unwrap_or_else(|e| panic!("{e}")));

/// `text` without the shapes an ASS event draws: what stands between a `\p1` block and the
/// next `\p0` is a list of coordinates, not words.
fn without_drawings(text: &str) -> Cow<'_, str> {
    if !DRAWING_TAG.is_match(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let (mut drawing, mut at) = (false, 0);
    for block in ASS_BLOCK.find_iter(text) {
        if !drawing {
            out.push_str(&text[at..block.start()]);
        }
        out.push_str(block.as_str());
        if let Some(mode) = DRAWING_TAG.captures_iter(block.as_str()).last() {
            drawing = mode[1].bytes().any(|d| d != b'0');
        }
        at = block.end();
    }
    if !drawing {
        out.push_str(&text[at..]);
    }
    Cow::Owned(out)
}

/// Text without HTML-like tags, ASS override blocks and drawings.
pub fn strip_tags(text: &str) -> String {
    let text = without_drawings(text);
    let without_html = HTML_TAG.replace_all(&text, "");
    ASS_BLOCK.replace_all(&without_html, "").replace("\\h", " ")
}

fn digit(c: char) -> Option<i64> {
    let zero = match c {
        '0'..='9' => '0',
        '\u{660}'..='\u{669}' => '\u{660}',
        '\u{6f0}'..='\u{6f9}' => '\u{6f0}',
        '\u{ff10}'..='\u{ff19}' => '\u{ff10}',
        _ => return None,
    };
    Some(i64::from(u32::from(c) - u32::from(zero)))
}

/// A time in milliseconds from its fields; `None` when one of them is not a number.
fn ms(h: &str, m: &str, s: &str, frac: &str) -> Option<i64> {
    let n = |t: &str| {
        // More digits than any time has would not fit the sum.
        if t.is_empty() || t.chars().nth(6).is_some() {
            return None;
        }
        t.chars().try_fold(0, |sum, c| Some(sum * 10 + digit(c)?))
    };
    // The fraction is read to the millisecond: `5` is half a second, `50` too.
    let thousandths: String = frac.chars().chain("000".chars()).take(3).collect();
    if frac.is_empty() {
        return None;
    }
    Some(((n(h)? * 60 + n(m)?) * 60 + n(s)?) * 1000 + n(&thousandths)?)
}

/// SubRip and WebVTT markup to ASS override tags.
fn html_to_ass(text: &str) -> String {
    let text = FONT_COLOR.replace_all(text, |c: &regex::Captures<'_>| {
        let value = c[1].to_ascii_lowercase();
        let rgb = if value.len() == 6 && value.chars().all(|c| c.is_ascii_hexdigit()) {
            value
        } else {
            named_color(&value).unwrap_or("ffffff").to_string()
        };
        format!("{{\\c&H{}{}{}&}}", &rgb[4..6], &rgb[2..4], &rgb[0..2])
    });
    let mut out = text.into_owned();
    for (from, to) in [
        ("<i>", "{\\i1}"),
        ("</i>", "{\\i0}"),
        ("<b>", "{\\b1}"),
        ("</b>", "{\\b0}"),
        ("<u>", "{\\u1}"),
        ("</u>", "{\\u0}"),
        ("<s>", "{\\s1}"),
        ("</s>", "{\\s0}"),
        ("</font>", "{\\c}"),
        ("<I>", "{\\i1}"),
        ("</I>", "{\\i0}"),
        ("<B>", "{\\b1}"),
        ("</B>", "{\\b0}"),
        ("<U>", "{\\u1}"),
        ("</U>", "{\\u0}"),
    ] {
        out = out.replace(from, to);
    }
    // What is left (WebVTT classes and voices) carries nothing ASS can show.
    HTML_TAG.replace_all(&out, "").into_owned()
}

fn named_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "white" => "ffffff",
        "black" => "000000",
        "red" => "ff0000",
        "green" => "00ff00",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "cyan" => "00ffff",
        "magenta" => "ff00ff",
        "gray" | "grey" => "808080",
        "orange" => "ffa500",
        "purple" => "800080",
        _ => return None,
    })
}

static ASS_TAG_SPLIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(i|b|u|s)([01])|\\c&H([0-9A-Fa-f]{6})&|\\c(?:&|\b)|\\1c&H([0-9A-Fa-f]{6})&")
        .unwrap_or_else(|e| panic!("{e}"))
});

/// How a document's text goes into SubRip or WebVTT, and what of the override blocks goes with
/// it besides italic, bold, underline, strike-out and colour.
#[derive(Debug, Clone, Copy)]
struct Kept {
    /// Text in braces that is no tag: words in a SubRip or WebVTT file, a comment in ASS.
    braces: bool,
    /// `\h` is the hard space of ASS; in the other formats it is text, such as `C:\home`.
    hard_spaces: bool,
    /// The placement tags, which SubRip players read.
    placement: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Placement {
    None,
    /// The alignment only: ASS coordinates mean nothing outside their script.
    Alignment,
    All,
}

/// ASS override tags to SubRip markup. Tags left open are closed, and lines without anything
/// are left out, as an empty line ends a cue.
fn ass_to_html(text: &str, kept: Kept) -> String {
    let text = without_drawings(text);
    // An alignment beside `\pos` or `\move` says which corner of the text stands there, not
    // where on the screen the text goes.
    let alignment_places = !(text.contains("\\pos(") || text.contains("\\move("));
    let mut out = String::with_capacity(text.len());
    let mut rest = &*text;
    let mut color_open = false;
    let mut open_tags: Vec<String> = Vec::new();
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let block = &rest[start + 1..start + end];
        rest = &rest[start + end + 1..];
        if kept.braces && !block.contains('\\') {
            let _ = write!(out, "{{{block}}}");
            continue;
        }
        let placed: String = POSITION_TAG
            .find_iter(block)
            .map(|m| m.as_str())
            .filter(|tag| match kept.placement {
                Placement::None => false,
                Placement::Alignment => alignment_places && tag.starts_with("\\an"),
                Placement::All => true,
            })
            .collect();
        if !placed.is_empty() {
            let _ = write!(out, "{{{placed}}}");
        }
        for c in ASS_TAG_SPLIT.captures_iter(block) {
            if let (Some(tag), Some(on)) = (c.get(1), c.get(2)) {
                let tag = tag.as_str();
                let open = open_tags.iter().position(|t| t == tag);
                match (on.as_str() == "1", open) {
                    (true, None) => {
                        open_tags.push(tag.to_string());
                        let _ = write!(out, "<{tag}>");
                    }
                    (false, Some(i)) => {
                        open_tags.remove(i);
                        let _ = write!(out, "</{tag}>");
                    }
                    _ => {}
                }
            } else if let Some(bgr) = c.get(3).or_else(|| c.get(4)) {
                let bgr = bgr.as_str();
                if color_open {
                    out.push_str("</font>");
                }
                let _ = write!(out, "<font color=\"#{}{}{}\">", &bgr[4..6], &bgr[2..4], &bgr[0..2]);
                color_open = true;
            } else if color_open {
                out.push_str("</font>");
                color_open = false;
            }
        }
    }
    out.push_str(rest);
    for tag in open_tags.iter().rev() {
        let _ = write!(out, "</{tag}>");
    }
    if color_open {
        out.push_str("</font>");
    }
    if kept.hard_spaces {
        out = out.replace("\\h", " ");
    }
    let lines: Vec<&str> = out.split('\n').filter(|line| !line.trim().is_empty()).collect();
    lines.join("\n").trim_end().to_string()
}

/// Whether a written cue has anything to read: markup alone shows nothing.
fn has_words(cue: &str) -> bool {
    let without_html = HTML_TAG.replace_all(cue, "");
    let without_tags = ASS_BLOCK.replace_all(&without_html, |c: &regex::Captures<'_>| {
        if c[0].contains('\\') { String::new() } else { c[0].to_string() }
    });
    !without_tags.trim().is_empty()
}

impl SubDoc {
    pub fn new(format: SubFormat) -> Self {
        Self {
            format,
            info: Vec::new(),
            styles: String::new(),
            extra: String::new(),
            events: Vec::new(),
            fps: 23.976,
        }
    }

    /// Reads a subtitle from its text. `fps` is for frame-based formats.
    pub fn parse(text: &str, fps: Option<f64>) -> Option<SubDoc> {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
        let format = SubFormat::detect(&text)?;
        let mut doc = SubDoc::new(format);
        if let Some(fps) = fps.filter(|f| *f > 1.0) {
            doc.fps = fps;
        }
        match format {
            SubFormat::Srt => doc.parse_srt(&text),
            SubFormat::Vtt => doc.parse_vtt(&text),
            SubFormat::Ass | SubFormat::Ssa => doc.parse_ass(&text),
            SubFormat::Microdvd => doc.parse_microdvd(&text),
            SubFormat::Mpl2 => doc.parse_mpl2(&text),
            SubFormat::Tmp => doc.parse_tmp(&text),
        }
        doc.events.retain(|e| e.end >= e.start);
        if doc.events.is_empty() { None } else { Some(doc) }
    }

    fn parse_srt(&mut self, text: &str) {
        let mut current: Option<Event> = None;
        let mut lines: Vec<&str> = Vec::new();
        // `followed`: a timing line comes next, not the end of the file.
        let flush =
            |current: &mut Option<Event>, lines: &mut Vec<&str>, events: &mut Vec<Event>, followed: bool| {
                if let Some(mut event) = current.take() {
                    while lines.last().is_some_and(|l| l.trim().is_empty()) {
                        lines.pop();
                    }
                    // A number alone just before the next timing line belongs to that cue.
                    if followed && lines.last().is_some_and(|l| l.trim().chars().all(|c| digit(c).is_some()))
                    {
                        lines.pop();
                    }
                    while lines.last().is_some_and(|l| l.trim().is_empty()) {
                        lines.pop();
                    }
                    event.text = html_to_ass(&lines.join("\n"));
                    events.push(event);
                }
                lines.clear();
            };
        for line in text.lines() {
            if let Some(c) = SRT_TIME.captures(line) {
                flush(&mut current, &mut lines, &mut self.events, true);
                current = ms(&c[1], &c[2], &c[3], &c[4])
                    .zip(ms(&c[5], &c[6], &c[7], &c[8]))
                    .map(|(start, end)| Event { start, end, style: "Default".into(), ..Event::default() });
            } else if current.is_some() {
                lines.push(line);
            }
        }
        flush(&mut current, &mut lines, &mut self.events, false);
    }

    fn parse_vtt(&mut self, text: &str) {
        for block in text.split("\n\n") {
            let mut lines = block.lines().skip_while(|l| l.trim().is_empty());
            let mut timing = None;
            let mut body = Vec::new();
            for line in lines.by_ref() {
                if timing.is_none() {
                    if let Some(c) = VTT_TIME.captures(line) {
                        let g = |i: usize| c.get(i).map(|m| m.as_str()).unwrap_or("0");
                        timing = ms(g(1), g(2), g(3), g(4)).zip(ms(g(5), g(6), g(7), g(8)));
                    }
                    continue;
                }
                body.push(line);
            }
            if let Some((start, end)) = timing {
                self.events.push(Event {
                    start,
                    end,
                    text: html_to_ass(&body.join("\n")),
                    style: "Default".into(),
                    ..Event::default()
                });
            }
        }
    }

    fn parse_ass(&mut self, text: &str) {
        let mut section = String::new();
        let mut format: Vec<String> = Vec::new();
        let mut styles = String::new();
        let mut extra = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = trimmed.to_ascii_lowercase();
                if section.contains("styles") {
                    styles.push_str(trimmed);
                    styles.push('\n');
                } else if section != "[events]" && section != "[script info]" {
                    extra.push_str(trimmed);
                    extra.push('\n');
                }
                continue;
            }
            match section.as_str() {
                "[script info]" => {
                    if trimmed.starts_with(';') || trimmed.is_empty() {
                        continue;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        self.info.push((k.trim().to_string(), v.trim().to_string()));
                    }
                }
                s if s.contains("styles") => {
                    if !trimmed.is_empty() {
                        styles.push_str(trimmed);
                        styles.push('\n');
                    }
                }
                "[events]" => {
                    if let Some(f) = trimmed.strip_prefix("Format:") {
                        format = f.split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
                        continue;
                    }
                    let (kind, rest) = match trimmed.split_once(':') {
                        Some((k, r)) => (k.trim(), r.trim_start()),
                        None => continue,
                    };
                    let comment = match kind {
                        "Dialogue" => false,
                        "Comment" => true,
                        _ => continue,
                    };
                    if format.is_empty() {
                        format = [
                            "layer", "start", "end", "style", "name", "marginl", "marginr", "marginv",
                            "effect", "text",
                        ]
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                    }
                    let fields: Vec<&str> = rest.splitn(format.len(), ',').collect();
                    let get = |name: &str| {
                        format
                            .iter()
                            .position(|f| f == name)
                            .and_then(|i| fields.get(i))
                            .map(|s| s.trim())
                            .unwrap_or("")
                    };
                    let time = |t: &str| {
                        let parts: Vec<&str> = t.split([':', '.']).collect();
                        if parts.len() == 4 { ms(parts[0], parts[1], parts[2], parts[3]) } else { None }
                    };
                    // A line whose times cannot be read shows at no known moment.
                    let Some((start, end)) = time(get("start")).zip(time(get("end"))) else { continue };
                    let text_index = format.iter().position(|f| f == "text").unwrap_or(format.len() - 1);
                    let raw_text = fields.get(text_index).copied().unwrap_or("");
                    self.events.push(Event {
                        start,
                        end,
                        text: raw_text.replace("\\N", "\n").replace("\\n", "\n"),
                        style: get("style").to_string(),
                        name: get("name").to_string(),
                        layer: get("layer").trim_start_matches("Marked=").parse().unwrap_or(0),
                        margin_l: get("marginl").parse().unwrap_or(0),
                        margin_r: get("marginr").parse().unwrap_or(0),
                        margin_v: get("marginv").parse().unwrap_or(0),
                        effect: get("effect").to_string(),
                        comment,
                    });
                }
                _ => {
                    if !trimmed.is_empty() {
                        extra.push_str(line);
                        extra.push('\n');
                    }
                }
            }
        }
        self.styles = styles;
        self.extra = extra;
    }

    fn parse_microdvd(&mut self, text: &str) {
        let mut lines = text.lines().peekable();
        // A first line of {1}{1}23.976 gives the frame rate.
        if let Some(first) = lines.peek()
            && let Some(c) = MICRODVD_LINE.captures(first)
            && c[1] == *"1"
            && c.get(2).map(|m| m.as_str()) == Some("1")
            && let Ok(fps) = c[3].trim().parse::<f64>()
        {
            // A rate no video has would put every line at no time a player can show.
            if fps.is_finite() && fps > 1.0 {
                self.fps = fps;
            }
            lines.next();
        }
        for line in lines {
            if let Some(c) = MICRODVD_LINE.captures(line.trim()) {
                let start: f64 = c[1].parse().unwrap_or(0.0);
                let end: f64 = c[2].parse().unwrap_or(start + self.fps * 3.0);
                let body = c[3].replace('|', "\n");
                let body = body.replace("{y:i}", "{\\i1}").replace("{Y:i}", "{\\i1}");
                self.events.push(Event {
                    start: (start / self.fps * 1000.0) as i64,
                    end: (end / self.fps * 1000.0) as i64,
                    text: body,
                    style: "Default".into(),
                    ..Event::default()
                });
            }
        }
    }

    fn parse_mpl2(&mut self, text: &str) {
        for line in text.lines() {
            if let Some(c) = MPL2_LINE.captures(line.trim()) {
                let start: i64 = c[1].parse().unwrap_or(0);
                let end: i64 = c[2].parse().unwrap_or(start.saturating_add(30));
                let body: Vec<String> = c[3]
                    .split('|')
                    .map(|l| match l.strip_prefix('/') {
                        Some(italic) => format!("{{\\i1}}{italic}{{\\i0}}"),
                        None => l.to_string(),
                    })
                    .collect();
                self.events.push(Event {
                    start: start.saturating_mul(100),
                    end: end.saturating_mul(100),
                    text: body.join("\n"),
                    style: "Default".into(),
                    ..Event::default()
                });
            }
        }
    }

    fn parse_tmp(&mut self, text: &str) {
        let mut parsed: Vec<(i64, String)> = Vec::new();
        for line in text.lines() {
            if let Some(c) = TMP_LINE.captures(line.trim())
                && let Some(start) = ms(&c[1], &c[2], &c[3], "0")
            {
                parsed.push((start, c[4].replace('|', "\n")));
            }
        }
        for (i, (start, body)) in parsed.iter().enumerate() {
            let next = parsed.get(i + 1).map(|p| p.0).unwrap_or(start + 4000);
            let end = (*start + 1000 + body.chars().count() as i64 * 60).min(next).max(start + 500);
            self.events.push(Event {
                start: *start,
                end,
                text: body.clone(),
                style: "Default".into(),
                ..Event::default()
            });
        }
    }

    /// The events that are shown, in order of time.
    pub fn sort(&mut self) {
        self.events.sort_by_key(|e| (e.start, e.end));
    }

    /// Writes the document in `format`.
    pub fn to_string_as(&self, format: SubFormat) -> String {
        match format {
            SubFormat::Srt => self.write_srt(),
            SubFormat::Vtt => self.write_vtt(),
            SubFormat::Ass | SubFormat::Ssa => self.write_ass(format == SubFormat::Ssa),
            SubFormat::Microdvd => self.write_microdvd(),
            SubFormat::Mpl2 => self.write_mpl2(),
            SubFormat::Tmp => self.write_tmp(),
        }
    }

    /// Writes the document in its own format.
    pub fn write(&self) -> String {
        self.to_string_as(self.format)
    }

    fn shown(&self) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(|e| !e.comment && !e.is_empty())
    }

    /// The events a SubRip or WebVTT file shows, each with its text as written there, in the
    /// order they start.
    fn cues(&self, vtt: bool) -> Vec<(&Event, String)> {
        let ass = matches!(self.format, SubFormat::Ass | SubFormat::Ssa);
        let kept = Kept {
            braces: matches!(self.format, SubFormat::Srt | SubFormat::Vtt),
            hard_spaces: ass,
            placement: match self.format {
                _ if vtt => Placement::None,
                _ if ass => Placement::Alignment,
                SubFormat::Srt => Placement::All,
                _ => Placement::None,
            },
        };
        let mut cues: Vec<(&Event, String)> = self
            .events
            .iter()
            .filter(|e| !e.comment)
            .map(|e| (e, ass_to_html(&e.text, kept)))
            .filter(|(_, text)| has_words(text))
            .collect();
        cues.sort_by_key(|(e, _)| e.start);
        cues
    }

    fn write_srt(&self) -> String {
        let mut out = String::new();
        for (i, (event, text)) in self.cues(false).into_iter().enumerate() {
            let _ = write!(
                out,
                "{}\n{} --> {}\n{text}\n\n",
                i + 1,
                srt_time(event.start, ','),
                srt_time(event.end, ','),
            );
        }
        out
    }

    fn write_vtt(&self) -> String {
        let mut out = String::from("WEBVTT\n\n");
        for (event, text) in self.cues(true) {
            let _ = write!(
                out,
                "{} --> {}\n{}\n\n",
                srt_time(event.start, '.'),
                srt_time(event.end, '.'),
                text.replace("<font ", "<c ").replace("</font>", "</c>")
            );
        }
        out
    }

    fn write_ass(&self, ssa: bool) -> String {
        let mut out = String::from("[Script Info]\n");
        let mut info = self.info.clone();
        if !info.iter().any(|(k, _)| k.eq_ignore_ascii_case("ScriptType")) {
            info.insert(0, ("ScriptType".into(), if ssa { "v4.00".into() } else { "v4.00+".into() }));
        }
        for (k, v) in &info {
            let _ = writeln!(out, "{k}: {v}");
        }
        out.push('\n');
        if self.styles.trim().is_empty() {
            if ssa {
                out.push_str("[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, AlphaLevel, Encoding\nStyle: Default,Arial,20,16777215,65535,65535,-2147483640,-1,0,1,2,2,2,10,10,10,0,1\n\n");
            } else {
                out.push_str("[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\n\n");
            }
        } else {
            out.push_str(self.styles.trim_end());
            out.push_str("\n\n");
        }
        out.push_str("[Events]\n");
        if ssa {
            out.push_str(
                "Format: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
            );
        } else {
            out.push_str("Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
        }
        for e in &self.events {
            let layer = if ssa { format!("Marked={}", e.layer) } else { e.layer.to_string() };
            let _ = writeln!(
                out,
                "{}: {},{},{},{},{},{:04},{:04},{:04},{},{}",
                if e.comment { "Comment" } else { "Dialogue" },
                layer,
                ass_time(e.start),
                ass_time(e.end),
                if e.style.is_empty() { "Default" } else { &e.style },
                e.name,
                e.margin_l,
                e.margin_r,
                e.margin_v,
                e.effect,
                e.text.replace('\n', "\\N")
            );
        }
        if !self.extra.trim().is_empty() {
            out.push('\n');
            out.push_str(&self.extra);
        }
        out
    }

    fn write_microdvd(&self) -> String {
        let mut out = format!("{{1}}{{1}}{:.3}\n", self.fps);
        for e in self.shown() {
            let start = (e.start as f64 / 1000.0 * self.fps).round() as i64;
            let end = (e.end as f64 / 1000.0 * self.fps).round() as i64;
            let _ = writeln!(out, "{{{start}}}{{{end}}}{}", strip_tags(&e.text).replace('\n', "|"));
        }
        out
    }

    fn write_mpl2(&self) -> String {
        let mut out = String::new();
        for e in self.shown() {
            let _ = writeln!(
                out,
                "[{}][{}]{}",
                e.start / 100,
                e.end / 100,
                strip_tags(&e.text).replace('\n', "|")
            );
        }
        out
    }

    fn write_tmp(&self) -> String {
        let mut out = String::new();
        for e in self.shown() {
            let s = e.start / 1000;
            let _ = writeln!(
                out,
                "{:02}:{:02}:{:02}:{}",
                s / 3600,
                s / 60 % 60,
                s % 60,
                strip_tags(&e.text).replace('\n', "|")
            );
        }
        out
    }

    /// Shifts every event by `delta` milliseconds; nothing starts before zero.
    pub fn shift(&mut self, delta: i64) {
        for e in &mut self.events {
            e.start = (e.start + delta).max(0);
            e.end = (e.end + delta).max(0);
        }
    }

    /// Maps every time through `f`.
    pub fn transform(&mut self, f: impl Fn(i64) -> i64) {
        for e in &mut self.events {
            e.start = f(e.start).max(0);
            e.end = f(e.end).max(0);
        }
    }
}

fn srt_time(ms: i64, sep: char) -> String {
    let ms = ms.max(0);
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn ass_time(ms: i64) -> String {
    let cs = ms.max(0) / 10;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

/// Whether bytes read as text look like a subtitle the application can use: Bazarr's
/// `is_valid`, which reads it and wants at least one event.
pub fn is_valid(text: &str) -> bool {
    SubDoc::parse(text, None).is_some_and(|doc| doc.events.iter().any(|e| !e.is_empty()))
}
