//! The text encodings definitions name, for pages, form values and URLs.

pub use encoding_rs::Encoding;

/// The encoding a definition names (`UTF-8`, `windows-1251`, `iso-8859-2`, `tis-620`).
pub fn lookup(name: &str) -> Option<&'static Encoding> {
    Encoding::for_label(name.trim().as_bytes())
}

/// Bytes of a page as text; a byte-order mark wins over the named encoding.
pub fn decode(bytes: &[u8], encoding: &'static Encoding) -> String {
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

/// Text as bytes of the encoding; characters it cannot hold become numeric references, as
/// browsers send them in forms.
pub fn encode(text: &str, encoding: &'static Encoding) -> Vec<u8> {
    let (bytes, _, _) = encoding.encode(text);
    bytes.into_owned()
}

/// `UrlEncode(encoding)`: the text's bytes in the encoding, URL-encoded.
pub fn url_encode(text: &str, encoding: &'static Encoding) -> String {
    super::template::url_encode_bytes(&encode(text, encoding))
}

/// `UrlDecode(encoding)`: `+` as a space and `%XX` as bytes of the encoding.
pub fn url_decode(text: &str, encoding: &'static Encoding) -> String {
    let bytes = encode(text, encoding);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    decode(&out, encoding)
}
