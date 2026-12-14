//! XML-RPC, as rTorrent and Aria2 speak it: a method call written as XML, and the answer or
//! fault read back. Also HTTP digest authentication, which rTorrent setups behind a web server
//! often ask for.

use std::fmt::Write as _;

use base64::Engine;

use crate::error::{Error, Result};

/// One XML-RPC value.
#[derive(Debug, Clone, PartialEq)]
pub enum XmlValue {
    Str(String),
    Int(i64),
    Bool(bool),
    Double(f64),
    Base64(Vec<u8>),
    Array(Vec<XmlValue>),
    Struct(Vec<(String, XmlValue)>),
    Nil,
}

impl XmlValue {
    pub fn str(text: impl Into<String>) -> Self {
        XmlValue::Str(text.into())
    }

    /// A list of texts.
    pub fn strings<S: AsRef<str>>(items: &[S]) -> Self {
        XmlValue::Array(items.iter().map(|s| XmlValue::Str(s.as_ref().to_string())).collect())
    }

    /// A struct of texts.
    pub fn string_struct(members: &[(&str, &str)]) -> Self {
        XmlValue::Struct(
            members.iter().map(|(k, v)| ((*k).to_string(), XmlValue::Str((*v).to_string()))).collect(),
        )
    }

    /// The value as text: a string, or a number written out.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            XmlValue::Str(text) => Some(text),
            _ => None,
        }
    }

    /// The value as text, whatever it is; empty for what has none.
    pub fn text(&self) -> String {
        match self {
            XmlValue::Str(text) => text.clone(),
            XmlValue::Int(n) => n.to_string(),
            XmlValue::Bool(b) => if *b { "1" } else { "0" }.to_string(),
            XmlValue::Double(d) => d.to_string(),
            _ => String::new(),
        }
    }

    /// The value as a whole number: a number, a boolean or a text holding a number.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            XmlValue::Int(n) => Some(*n),
            XmlValue::Bool(b) => Some(i64::from(*b)),
            XmlValue::Double(d) => Some(*d as i64),
            XmlValue::Str(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[XmlValue]> {
        match self {
            XmlValue::Array(items) => Some(items),
            _ => None,
        }
    }

    /// A member of a struct.
    pub fn member(&self, name: &str) -> Option<&XmlValue> {
        match self {
            XmlValue::Struct(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    fn write(&self, out: &mut String) {
        out.push_str("<value>");
        match self {
            XmlValue::Str(text) => {
                out.push_str("<string>");
                escape(text, out);
                out.push_str("</string>");
            }
            XmlValue::Int(n) => {
                if i32::try_from(*n).is_ok() {
                    let _ = write!(out, "<i4>{n}</i4>");
                } else {
                    let _ = write!(out, "<i8>{n}</i8>");
                }
            }
            XmlValue::Bool(b) => {
                let _ = write!(out, "<boolean>{}</boolean>", u8::from(*b));
            }
            XmlValue::Double(d) => {
                let _ = write!(out, "<double>{d}</double>");
            }
            XmlValue::Base64(bytes) => {
                out.push_str("<base64>");
                out.push_str(&base64::engine::general_purpose::STANDARD.encode(bytes));
                out.push_str("</base64>");
            }
            XmlValue::Array(items) => {
                out.push_str("<array><data>");
                for item in items {
                    item.write(out);
                }
                out.push_str("</data></array>");
            }
            XmlValue::Struct(members) => {
                out.push_str("<struct>");
                for (name, value) in members {
                    out.push_str("<member><name>");
                    escape(name, out);
                    out.push_str("</name>");
                    value.write(out);
                    out.push_str("</member>");
                }
                out.push_str("</struct>");
            }
            XmlValue::Nil => out.push_str("<nil/>"),
        }
        out.push_str("</value>");
    }
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

/// The body of a call of `method` with `params`.
pub fn call(method: &str, params: &[XmlValue]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><methodCall><methodName>");
    escape(method, &mut out);
    out.push_str("</methodName>");
    if !params.is_empty() {
        out.push_str("<params>");
        for param in params {
            out.push_str("<param>");
            param.write(&mut out);
            out.push_str("</param>");
        }
        out.push_str("</params>");
    }
    out.push_str("</methodCall>");
    out
}

/// What an answer amounts to: the value, or the fault the server reported.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Value(XmlValue),
    Fault { code: i64, message: String },
}

fn child<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &str) -> Option<roxmltree::Node<'a, 'input>> {
    node.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn read_value(node: roxmltree::Node<'_, '_>) -> XmlValue {
    let Some(inner) = node.children().find(|c| c.is_element()) else {
        // A value without a type is a string.
        return XmlValue::Str(node.text().unwrap_or("").to_string());
    };
    let text = || inner.text().unwrap_or("").trim().to_string();
    match inner.tag_name().name() {
        "string" => XmlValue::Str(inner.text().unwrap_or("").to_string()),
        "i4" | "i8" | "int" => text().parse().map(XmlValue::Int).unwrap_or(XmlValue::Str(text())),
        "boolean" => XmlValue::Bool(text() == "1" || text().eq_ignore_ascii_case("true")),
        "double" => text().parse().map(XmlValue::Double).unwrap_or(XmlValue::Str(text())),
        "base64" => {
            let cleaned: String = text().chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD
                .decode(cleaned)
                .map(XmlValue::Base64)
                .unwrap_or(XmlValue::Nil)
        }
        "array" => XmlValue::Array(
            child(inner, "data")
                .map(|data| {
                    data.children()
                        .filter(|c| c.is_element() && c.tag_name().name() == "value")
                        .map(read_value)
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "struct" => XmlValue::Struct(
            inner
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "member")
                .filter_map(|member| {
                    let name = child(member, "name")?.text().unwrap_or("").to_string();
                    let value = child(member, "value").map(read_value).unwrap_or(XmlValue::Nil);
                    Some((name, value))
                })
                .collect(),
        ),
        "nil" => XmlValue::Nil,
        _ => XmlValue::Str(text()),
    }
}

/// Reads a method response.
pub fn parse(text: &str) -> std::result::Result<Answer, String> {
    let document =
        roxmltree::Document::parse(text).map_err(|error| format!("the answer is not XML: {error}"))?;
    let root = document.root_element();
    if root.tag_name().name() != "methodResponse" {
        return Err("the answer is not an XML-RPC method response".into());
    }
    if let Some(fault) = child(root, "fault") {
        let value = child(fault, "value").map(read_value).unwrap_or(XmlValue::Nil);
        let code = value.member("faultCode").and_then(XmlValue::as_i64).unwrap_or(0);
        let message = value.member("faultString").map(XmlValue::text).unwrap_or_default();
        return Ok(Answer::Fault { code, message });
    }
    let value = child(root, "params")
        .and_then(|params| child(params, "param"))
        .and_then(|param| child(param, "value"))
        .map(read_value)
        .unwrap_or(XmlValue::Nil);
    Ok(Answer::Value(value))
}

/// Reads a method response; a fault is an error of the client called `client`.
pub fn result(client: &str, text: &str) -> Result<XmlValue> {
    match parse(text) {
        Ok(Answer::Value(value)) => Ok(value),
        Ok(Answer::Fault { code, message }) => {
            Err(Error::client(client, format!("returned error code {code}: {message}")))
        }
        Err(problem) => {
            Err(Error::client(client, format!("{problem}: {}", crate::connection::snippet(text))))
        }
    }
}

// ----- digest authentication ---------------------------------------------------------------------

/// A digest challenge, from a `WWW-Authenticate` header.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub algorithm: String,
    pub qop_auth: bool,
}

/// The parameters of an authentication header, after the scheme.
fn auth_params(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim().trim_start_matches(',').trim().to_ascii_lowercase();
        rest = rest[eq + 1..].trim_start();
        let value;
        if let Some(stripped) = rest.strip_prefix('"') {
            let mut end = None;
            let mut escaped = false;
            for (i, c) in stripped.char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    end = Some(i);
                    break;
                }
            }
            let end = end.unwrap_or(stripped.len());
            value = stripped[..end].replace("\\\"", "\"");
            rest = stripped.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = &rest[end..];
        }
        rest = rest.trim_start().trim_start_matches(',').trim_start();
        out.push((name, value));
    }
    out
}

impl DigestChallenge {
    /// The digest challenge among `WWW-Authenticate` header values, if there is one.
    pub fn find<'a>(headers: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        headers.into_iter().find_map(|header| {
            let header = header.trim();
            let rest = header.get(..6).filter(|s| s.eq_ignore_ascii_case("digest")).map(|_| &header[6..])?;
            let params = auth_params(rest);
            let get = |name: &str| params.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
            Some(Self {
                realm: get("realm").unwrap_or_default(),
                nonce: get("nonce")?,
                opaque: get("opaque"),
                algorithm: get("algorithm").unwrap_or_else(|| "MD5".into()),
                qop_auth: get("qop")
                    .is_some_and(|q| q.split(',').any(|v| v.trim().eq_ignore_ascii_case("auth"))),
            })
        })
    }

    fn hash(&self, text: &str) -> String {
        use sha2::Digest as _;
        if self.algorithm.to_ascii_uppercase().starts_with("SHA-256") {
            hex::encode(sha2::Sha256::digest(text.as_bytes()))
        } else {
            hex::encode(md5::Md5::digest(text.as_bytes()))
        }
    }

    /// The `Authorization` value for a request of `method` to `uri` (path and query), the
    /// `count`th with this nonce.
    pub fn authorization(
        &self,
        username: &str,
        password: &str,
        method: &str,
        uri: &str,
        count: u32,
    ) -> String {
        let cnonce = {
            use sha1::Digest as _;
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            hex::encode(sha1::Sha1::digest(format!("{nanos}:{count}:{}", self.nonce).as_bytes()))[..16]
                .to_string()
        };
        let mut ha1 = self.hash(&format!("{username}:{}:{password}", self.realm));
        if self.algorithm.to_ascii_lowercase().ends_with("-sess") {
            ha1 = self.hash(&format!("{ha1}:{}:{cnonce}", self.nonce));
        }
        let ha2 = self.hash(&format!("{method}:{uri}"));
        let nc = format!("{count:08x}");
        let response = if self.qop_auth {
            self.hash(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", self.nonce))
        } else {
            self.hash(&format!("{ha1}:{}:{ha2}", self.nonce))
        };
        let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut header = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", algorithm={}, response=\"{response}\"",
            quote(username),
            quote(&self.realm),
            quote(&self.nonce),
            quote(uri),
            self.algorithm
        );
        if self.qop_auth {
            let _ = write!(header, ", qop=auth, nc={nc}, cnonce=\"{cnonce}\"");
        }
        if let Some(opaque) = &self.opaque {
            let _ = write!(header, ", opaque=\"{}\"", quote(opaque));
        }
        header
    }
}
