//! Finding a subtitle file's text encoding and turning it into UTF-8, as subliminal_patch's
//! `guess_encoding` does: a byte order mark first, then UTF-8, then the encodings the
//! subtitle's language is usually written in, then a detector.

use encoding_rs::Encoding;

use crate::language::Language;

/// The encodings tried for a language, after UTF-8 (by WHATWG label).
fn language_encodings(language: Option<&Language>) -> &'static [&'static str] {
    let code = language.map(|l| l.official_code3()).unwrap_or("");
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
        "pol" | "cze" | "ces" | "slk" | "slo" | "hun" | "bos" | "hbs" | "hrv" | "rsb" | "ron" | "rum" => {
            &["windows-1250", "iso-8859-2"]
        }
        "bul" | "mkd" | "mac" | "rus" | "ukr" | "bel" => &["windows-1251", "iso-8859-5"],
        "srp" => &["windows-1250", "windows-1251"],
        "vie" => &["windows-1258"],
        "lit" | "lav" | "est" => &["windows-1257", "iso-8859-13", "iso-8859-4"],
        _ => &["windows-1252", "iso-8859-15"],
    }
}

/// Whether `bytes` decode cleanly as `encoding`. Single-byte encodings that map every byte
/// are judged by how many control characters come out.
fn decodes(encoding: &'static Encoding, bytes: &[u8]) -> bool {
    let (text, _, malformed) = encoding.decode(bytes);
    if malformed {
        return false;
    }
    let controls =
        text.chars().filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{feff}')).count();
    controls * 200 <= text.chars().count().max(1)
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
    for label in language_encodings(language) {
        if let Some(encoding) = Encoding::for_label(label.as_bytes())
            && decodes(encoding, bytes)
        {
            return encoding;
        }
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
