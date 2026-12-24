//! Finding a subtitle file's text encoding and turning it into UTF-8, as subliminal_patch's
//! `guess_encoding` does: a byte order mark first, then UTF-8, then the encodings the
//! subtitle's language is usually written in, then a detector.

use encoding_rs::Encoding;

use crate::language::Language;

/// The encodings tried for a language, after UTF-8 (by WHATWG label).
fn language_encodings(bytes: &[u8], language: Option<&Language>) -> &'static [&'static str] {
    let code = match language.map(|l| l.official_code3()).unwrap_or("") {
        // Written in both alphabets, whose encodings accept each other's bytes: the letters
        // decide, and the lists are those of Russian and Croatian.
        "srp" | "hbs" => {
            if is_cyrillic(bytes) {
                "rus"
            } else {
                "hrv"
            }
        }
        code => code,
    };
    match code {
        "zho" => &["gbk", "gb18030", "big5", "utf-16le"],
        "jpn" => &["shift_jis", "euc-jp", "iso-2022-jp"],
        "tha" => &["windows-874"],
        "kor" => &["euc-kr"],
        "ara" | "fas" | "per" => &["windows-1256", "utf-16le", "iso-8859-6"],
        "heb" => &["windows-1255", "iso-8859-8"],
        "tur" => &["windows-1254", "iso-8859-3"],
        "ell" | "gre" | "grc" => &["windows-1253", "iso-8859-7"],
        "slv" => &["windows-1250", "iso-8859-2", "iso-8859-4"],
        "sqi" | "alb" => &["windows-1250", "iso-8859-2", "windows-1252", "iso-8859-15"],
        "pol" | "cze" | "ces" | "slk" | "slo" | "hun" | "bos" | "hrv" | "rsb" | "ron" | "rum" => {
            &["windows-1250", "iso-8859-2"]
        }
        "bul" | "mkd" | "mac" | "rus" | "ukr" | "bel" => &["windows-1251", "iso-8859-5"],
        "vie" => &["windows-1258"],
        "lit" | "lav" | "est" => &["windows-1257", "iso-8859-13", "iso-8859-4"],
        _ => &["windows-1252", "iso-8859-15"],
    }
}

/// Whether text in an 8-bit encoding is Cyrillic: its letters are beyond ASCII and stand side
/// by side, while the few such letters of a Latin alphabet stand between ASCII ones.
fn is_cyrillic(bytes: &[u8]) -> bool {
    let (mut together, mut alone) = (0, 0);
    for run in bytes.split(u8::is_ascii) {
        match run.len() {
            0 => {}
            1 => alone += 1,
            n => together += n,
        }
    }
    let ascii_letters = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    together > alone && together * 8 > ascii_letters
}

/// How many characters `bytes` give as `encoding` that no subtitle has: control characters,
/// the private-use ones an encoding gives for bytes without a character of their own, and the
/// replacements for bytes that cannot be read. `None` when there are too many of them for the
/// text to be in this encoding, a few damaged bytes included.
fn doubtful(encoding: &'static Encoding, bytes: &[u8]) -> Option<usize> {
    let (text, _, _) = encoding.decode(bytes);
    let strange = text
        .chars()
        .filter(|c| match *c {
            '\n' | '\r' | '\t' => false,
            '\u{e000}'..='\u{f8ff}' | char::REPLACEMENT_CHARACTER => true,
            c => c.is_control(),
        })
        .count();
    (strange * 200 <= text.chars().count().max(1)).then_some(strange)
}

/// Whether the bytes hold as many zero bytes as UTF-16 gives a subtitle: its numbers, times and
/// line ends are ASCII, so at least every tenth character has one.
fn may_be_utf16(bytes: &[u8]) -> bool {
    bytes.iter().filter(|b| **b == 0).count() * 20 > bytes.len()
}

/// Whether most of what `bytes` give beyond ASCII is half-width katakana, which subtitles
/// hardly use: Japanese in EUC-JP reads as Shift_JIS that way.
fn mostly_half_width(encoding: &'static Encoding, bytes: &[u8]) -> bool {
    let (text, _, _) = encoding.decode(bytes);
    let beyond = text.chars().filter(|c| !c.is_ascii());
    let half = beyond.clone().filter(|c| ('\u{ff61}'..='\u{ff9f}').contains(c)).count();
    half * 2 > beyond.count()
}

/// The encoding of a subtitle's bytes. `language` steers the guess.
pub fn guess(bytes: &[u8], language: Option<&Language>) -> &'static Encoding {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return encoding;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return encoding_rs::UTF_8;
    }
    // Text without a BOM that has a zero byte in every other place is UTF-16.
    if bytes.len() > 8 {
        let zeros_odd = bytes.iter().skip(1).step_by(2).take(400).filter(|b| **b == 0).count();
        let zeros_even = bytes.iter().step_by(2).take(400).filter(|b| **b == 0).count();
        if zeros_odd > 150 {
            return encoding_rs::UTF_16LE;
        }
        if zeros_even > 150 {
            return encoding_rs::UTF_16BE;
        }
    }
    // Several encodings may accept the same bytes: Traditional Chinese in Big5 also decodes as
    // GBK, only with private-use characters in between. The one with the fewest doubtful
    // characters fits; the order of the list decides between equals.
    let fitting = language_encodings(bytes, language)
        .iter()
        .filter_map(|label| Encoding::for_label(label.as_bytes()))
        // Any bytes read as UTF-16 give letters of some script, so that a control character in
        // text of another encoding would count for nothing there.
        .filter(|encoding| *encoding != encoding_rs::UTF_16LE || may_be_utf16(bytes))
        .filter_map(|encoding| Some((doubtful(encoding, bytes)?, encoding)))
        .min_by_key(|(strange, encoding)| (mostly_half_width(encoding, bytes), *strange));
    if let Some((_, encoding)) = fitting {
        return encoding;
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    detector.feed(bytes, true);
    detector.guess(None, chardetng::Utf8Detection::Allow)
}

/// The text of a subtitle's bytes, and the encoding they were in.
pub fn decode(bytes: &[u8], language: Option<&Language>) -> (String, &'static str) {
    let encoding = guess(bytes, language);
    let (text, _, _) = encoding.decode(bytes);
    let text = text.trim_start_matches('\u{feff}').to_string();
    (text, encoding.name())
}

/// The text written back in `encoding` (by label); UTF-8 when the label is not known or the
/// text cannot be written in it.
pub fn encode(text: &str, label: &str) -> Vec<u8> {
    match Encoding::for_label(label.as_bytes()) {
        Some(encoding) if encoding != encoding_rs::UTF_8 && encoding.output_encoding() == encoding => {
            let (bytes, _, unmappable) = encoding.encode(text);
            if unmappable { text.as_bytes().to_vec() } else { bytes.into_owned() }
        }
        _ => text.as_bytes().to_vec(),
    }
}
