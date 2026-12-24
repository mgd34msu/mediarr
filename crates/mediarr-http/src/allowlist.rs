//! Read allowlists: the complete set of requests that may be sent to a guarded host.
//!
//! A guarded host is default-deny. A request is let through only when it matches a rule here.
//! Method alone is not a safe signal: several services mutate on GET (SABnzbd `mode=pause`, Plex
//! `/library/sections/1/refresh`) and others read over POST (JSON-RPC), so rules name the exact
//! paths, query modes and RPC methods that are known to be reads or authentication handshakes.

use http::Method;
use regex::Regex;

/// Why a rule lets a request through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    /// An authentication handshake needed before reads are possible.
    Auth,
}

#[derive(Debug, Clone)]
enum Matcher {
    /// GET or HEAD on a path, any query string.
    Get { path: Regex },
    /// GET or HEAD where a query parameter selects the operation. Only the listed parameters
    /// may appear at all: services of this kind turn reads into writes with extra parameters.
    GetWithQuery {
        path: Regex,
        param: &'static str,
        allowed: &'static [&'static str],
        allowed_params: &'static [&'static str],
    },
    /// POST with a JSON object body whose string field selects the operation (JSON-RPC style).
    PostJsonField {
        path: Regex,
        field: &'static str,
        allowed: &'static [&'static str],
        /// The only keys the top-level object may have.
        envelope: &'static [&'static str],
    },
    /// POST of one XML-RPC call. Only the way this application writes such a call is known.
    PostXmlRpc {
        path: Regex,
        /// Methods that are reads whatever is given to them.
        methods: &'static [&'static str],
        /// Whole calls of methods that carry out what is given to them.
        calls: Vec<String>,
    },
    /// POST of a login request.
    PostAuth { path: Regex },
}

#[derive(Debug, Clone)]
struct Rule {
    name: &'static str,
    matcher: Matcher,
}

/// The set of requests allowed against one kind of service.
#[derive(Debug, Clone)]
pub struct ReadAllowlist {
    name: &'static str,
    deny: Vec<(&'static str, Regex)>,
    /// Query parameter names that turn a read into something else on this service.
    forbidden_params: Vec<(&'static str, Regex)>,
    rules: Vec<Rule>,
}

/// A request reduced to what rules can inspect. `path` is relative to the service base path,
/// percent-decoded and free of anything ambiguous (see `policy::canonical_path`).
#[derive(Debug)]
pub struct Candidate<'a> {
    pub method: &'a Method,
    pub path: &'a str,
    pub query: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub rule: &'static str,
    pub access: Access,
    /// Replacement body to send, when the rule re-encodes the body.
    pub body: Option<Vec<u8>>,
}

/// Compiles a pattern that must match the whole path. Matching ignores letter case: the servers
/// behind these lists route case-insensitively, so a rule must not be dodged by changing case.
fn anchored(pattern: &str) -> Regex {
    Regex::new(&format!("(?i)^(?:{pattern})$"))
        .unwrap_or_else(|e| panic!("invalid allowlist pattern {pattern:?}: {e}"))
}

/// The method an XML-RPC body calls, when it is written as this application writes it: one call
/// and nothing else, with every text in it escaped.
fn xml_rpc_method(body: &str) -> Option<&str> {
    let call = body.strip_prefix(r#"<?xml version="1.0" encoding="utf-8"?><methodCall><methodName>"#)?;
    let (method, rest) = call.split_once("</methodName>")?;
    let params = rest.strip_suffix("</methodCall>")?;
    let plain = method.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'));
    let enclosed = params.is_empty() || (params.starts_with("<params>") && params.ends_with("</params>"));
    let lower = params.to_ascii_lowercase();
    let another = ["methodcall", "methodname", "<!", "<?"].iter().any(|mark| lower.contains(mark));
    (plain && enclosed && !another).then_some(method)
}

/// JSON parsing that refuses what lenient parsers disagree about.
mod strict_json {
    use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
    use serde_json::{Map, Number, Value};

    struct Strict;

    impl<'de> DeserializeSeed<'de> for Strict {
        type Value = Value;
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
            d.deserialize_any(self)
        }
    }

    impl<'de> Visitor<'de> for Strict {
        type Value = Value;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON value")
        }
        fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
            Ok(Value::Bool(v))
        }
        fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
            Ok(Value::Number(v.into()))
        }
        fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
            Ok(Value::Number(v.into()))
        }
        fn visit_f64<E: Error>(self, v: f64) -> Result<Value, E> {
            Number::from_f64(v).map(Value::Number).ok_or_else(|| E::custom("number is not finite"))
        }
        fn visit_str<E>(self, v: &str) -> Result<Value, E> {
            Ok(Value::String(v.to_string()))
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut out = Vec::new();
            while let Some(v) = seq.next_element_seed(Strict)? {
                out.push(v);
            }
            Ok(Value::Array(out))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut out = Map::new();
            while let Some(key) = map.next_key::<String>()? {
                if out.contains_key(&key) {
                    return Err(A::Error::custom(format!("key `{key}` appears twice")));
                }
                out.insert(key, map.next_value_seed(Strict)?);
            }
            Ok(Value::Object(out))
        }
    }

    /// Parses a complete JSON document, refusing duplicate keys at any depth.
    pub fn parse(bytes: &[u8]) -> Result<Value, String> {
        let mut de = serde_json::Deserializer::from_slice(bytes);
        let value =
            Strict.deserialize(&mut de).map_err(|e| format!("request body is not acceptable JSON: {e}"))?;
        de.end().map_err(|_| "request body has content after the JSON value".to_string())?;
        Ok(value)
    }

    /// True if any object below the top level has a key equal to `field`.
    pub fn nested_key(value: &Value, field: &str, top: bool) -> bool {
        match value {
            Value::Object(map) => {
                map.iter().any(|(k, v)| (!top && k == field) || nested_key(v, field, false))
            }
            Value::Array(items) => items.iter().any(|v| nested_key(v, field, false)),
            _ => false,
        }
    }

    /// Writes the object with `field` first and the remaining keys in sorted order.
    pub fn canonical(map: &Map<String, Value>, field: &str) -> Result<Vec<u8>, String> {
        let encode = |v: &dyn Fn() -> serde_json::Result<String>| v().map_err(|e| e.to_string());
        let mut keys: Vec<&String> = map.keys().filter(|k| k.as_str() != field).collect();
        keys.sort();
        let mut out = String::from("{");
        out.push_str(&encode(&|| serde_json::to_string(field))?);
        out.push(':');
        out.push_str(&encode(&|| serde_json::to_string(&map[field]))?);
        for key in keys {
            out.push(',');
            out.push_str(&encode(&|| serde_json::to_string(key))?);
            out.push(':');
            out.push_str(&encode(&|| serde_json::to_string(&map[key]))?);
        }
        out.push('}');
        Ok(out.into_bytes())
    }
}

impl ReadAllowlist {
    pub fn builder(name: &'static str) -> Builder {
        Builder {
            list: ReadAllowlist { name, deny: Vec::new(), forbidden_params: Vec::new(), rules: Vec::new() },
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the matching rule, or the reason the request is refused.
    pub fn evaluate(&self, c: &Candidate<'_>) -> Result<Allowed, String> {
        for (name, re) in &self.deny {
            if re.is_match(c.path) {
                return Err(format!("path is on the {} deny list ({name})", self.name));
            }
        }
        for (name, re) in &self.forbidden_params {
            if let Some((k, _)) = c.query.iter().find(|(k, _)| re.is_match(k)) {
                return Err(format!("query parameter `{k}` is refused on {} ({name})", self.name));
            }
        }
        let is_get = c.method == Method::GET || c.method == Method::HEAD;
        let is_post = c.method == Method::POST;
        let read = |rule: &Rule| Ok(Allowed { rule: rule.name, access: Access::Read, body: None });
        for rule in &self.rules {
            match &rule.matcher {
                Matcher::Get { path } => {
                    if is_get && path.is_match(c.path) {
                        return read(rule);
                    }
                }
                Matcher::GetWithQuery { path, param, allowed, allowed_params } => {
                    // Another rule can be for the same path with another parameter.
                    let selects = c.query.iter().any(|(k, _)| k.eq_ignore_ascii_case(param));
                    if !(is_get && path.is_match(c.path) && selects) {
                        continue;
                    }
                    if let Some((k, _)) = c.query.iter().find(|(k, _)| {
                        !k.eq_ignore_ascii_case(param)
                            && !allowed_params.iter().any(|a| k.eq_ignore_ascii_case(a))
                    }) {
                        return Err(format!(
                            "query parameter `{k}` is not known to be harmless on {}",
                            self.name
                        ));
                    }
                    let values: Vec<&str> = c
                        .query
                        .iter()
                        .filter(|(k, _)| k.eq_ignore_ascii_case(param))
                        .map(|(_, v)| v.as_str())
                        .collect();
                    let [value] = values.as_slice() else {
                        return Err(format!("query must carry exactly one `{param}` parameter"));
                    };
                    if !allowed.contains(value) {
                        return Err(format!("`{param}={value}` is not a read operation"));
                    }
                    return read(rule);
                }
                Matcher::PostJsonField { path, field, allowed, envelope } => {
                    if !(is_post && path.is_match(c.path)) {
                        continue;
                    }
                    let Some(body) = c.body else {
                        return Err("request body is required to classify this call".into());
                    };
                    let json = strict_json::parse(body)?;
                    // A JSON-RPC batch would let a mutation ride along with a read.
                    let Some(obj) = json.as_object() else {
                        return Err("request body must be a single JSON object".into());
                    };
                    if let Some(key) = obj.keys().find(|k| !envelope.contains(&k.as_str())) {
                        return Err(format!("request body has an unexpected key `{key}`"));
                    }
                    let Some(value) = obj.get(*field).and_then(|v| v.as_str()) else {
                        return Err(format!("request body has no string `{field}`"));
                    };
                    if !allowed.contains(&value) {
                        return Err(format!("`{field}: {value}` is not a read operation"));
                    }
                    // Some servers find the selector by searching the text instead of parsing
                    // it, so it must be unmistakable: never as a nested key, and exactly once
                    // in the bytes that are sent.
                    if strict_json::nested_key(&json, field, true) {
                        return Err(format!("request body uses `{field}` as a nested key"));
                    }
                    let canonical = strict_json::canonical(obj, field)?;
                    let needle = format!("\"{field}\"");
                    let text = String::from_utf8_lossy(&canonical);
                    if text.matches(&needle).count() != 1 || !text.starts_with(&format!("{{{needle}:")) {
                        return Err(format!("request body mentions `{field}` more than once"));
                    }
                    let access = if value.contains("auth") || value.contains("login") {
                        Access::Auth
                    } else {
                        Access::Read
                    };
                    return Ok(Allowed { rule: rule.name, access, body: Some(canonical) });
                }
                Matcher::PostXmlRpc { path, methods, calls } => {
                    if !(is_post && path.is_match(c.path)) {
                        continue;
                    }
                    let body = c.body.and_then(|body| std::str::from_utf8(body).ok());
                    let Some(body) = body else {
                        return Err("request body is required to classify this call".into());
                    };
                    let Some(method) = xml_rpc_method(body) else {
                        return Err("request body is not a single XML-RPC call".into());
                    };
                    if !methods.contains(&method) && !calls.iter().any(|call| call == body) {
                        return Err(format!("the call `{method}` is not a read operation"));
                    }
                    return read(rule);
                }
                Matcher::PostAuth { path } => {
                    if is_post && path.is_match(c.path) {
                        return Ok(Allowed { rule: rule.name, access: Access::Auth, body: None });
                    }
                }
            }
        }
        Err(format!(
            "{} {} is not on the {} read allowlist",
            c.method,
            crate::audit::redact_path(c.path),
            self.name
        ))
    }
}

/// Builds a [`ReadAllowlist`]. Patterns are regular expressions matched against the whole path.
#[derive(Debug)]
pub struct Builder {
    list: ReadAllowlist,
}

impl Builder {
    /// Paths refused even if a later rule would match.
    pub fn deny(mut self, name: &'static str, path: &str) -> Self {
        self.list.deny.push((name, anchored(path)));
        self
    }

    pub fn get(mut self, name: &'static str, path: &str) -> Self {
        self.list.rules.push(Rule { name, matcher: Matcher::Get { path: anchored(path) } });
        self
    }

    /// Query parameter names (a regular expression matched against the whole name, ignoring
    /// case) that are refused on every rule of this list.
    pub fn forbid_query(mut self, name: &'static str, param: &str) -> Self {
        self.list.forbidden_params.push((name, anchored(param)));
        self
    }

    pub fn get_with_query(
        mut self,
        name: &'static str,
        path: &str,
        param: &'static str,
        allowed: &'static [&'static str],
        allowed_params: &'static [&'static str],
    ) -> Self {
        self.list.rules.push(Rule {
            name,
            matcher: Matcher::GetWithQuery { path: anchored(path), param, allowed, allowed_params },
        });
        self
    }

    pub fn post_json_field(
        mut self,
        name: &'static str,
        path: &str,
        field: &'static str,
        allowed: &'static [&'static str],
        envelope: &'static [&'static str],
    ) -> Self {
        self.list.rules.push(Rule {
            name,
            matcher: Matcher::PostJsonField { path: anchored(path), field, allowed, envelope },
        });
        self
    }

    /// XML-RPC calls: of `methods` with whatever parameters, and exactly the `calls` given whole.
    pub fn post_xml_rpc(
        mut self,
        name: &'static str,
        path: &str,
        methods: &'static [&'static str],
        calls: Vec<String>,
    ) -> Self {
        self.list
            .rules
            .push(Rule { name, matcher: Matcher::PostXmlRpc { path: anchored(path), methods, calls } });
        self
    }

    pub fn post_auth(mut self, name: &'static str, path: &str) -> Self {
        self.list.rules.push(Rule { name, matcher: Matcher::PostAuth { path: anchored(path) } });
        self
    }

    pub fn build(self) -> ReadAllowlist {
        self.list
    }
}

/// Allowlists for the services that can appear in `.env.live`.
pub mod services {
    use super::ReadAllowlist;

    /// One path segment of an arr API: a plain word or a plain number. The servers accept
    /// other spellings of a number in a route (`+1`, ` 1`), so a rule written for digits could
    /// be dodged by them; here they match nothing at all.
    const SEGMENT: &str = r"(?:[A-Za-z][A-Za-z0-9_.-]*|[0-9]+)";

    /// Sonarr, Radarr, Lidarr. GET under `/api` is a read, except interactive release search,
    /// which sends queries out through the user's indexers.
    pub fn arr() -> ReadAllowlist {
        ReadAllowlist::builder("arr")
            .deny("interactive release search queries real indexers", r"/api/v[0-9]+/release(/.*)?")
            .deny("indexer feed proxy", r"/api/v[0-9]+/indexer/[^/]+/(newznab|download)(/.*)?")
            .get("api", &format!(r"/api(/v[0-9]+(/{SEGMENT})*)?"))
            .get("feed", r"/feed/v[0-9]+/calendar/[A-Za-z][A-Za-z0-9_.-]*")
            .get("ping", r"/ping")
            .get("artwork", &format!(r"/MediaCover(Proxy)?(/{SEGMENT})+"))
            .build()
    }

    /// Prowlarr. As `arr`, and additionally no searches: Prowlarr records every query in its history
    /// and spends the user's indexer API quota.
    pub fn prowlarr() -> ReadAllowlist {
        ReadAllowlist::builder("prowlarr")
            .deny("search is recorded in history and queries real indexers", r"/api/v[0-9]+/search(/.*)?")
            .deny("indexer feed proxy", r"/api/v[0-9]+/indexer/[^/]+/(newznab|download)(/.*)?")
            .deny("indexer feed proxy", r"/[^/]+/(api|download)(/.*)?")
            .get("api", &format!(r"/api(/v[0-9]+(/{SEGMENT})*)?"))
            .get("ping", r"/ping")
            .build()
    }

    /// Bazarr. Explicit list: several Bazarr GET handlers write configuration or query providers.
    /// Left out although they look like reads: `providers` (listing them rewrites the file of
    /// throttled providers) and `system/backups` (listing them creates the backup folder).
    pub fn bazarr() -> ReadAllowlist {
        ReadAllowlist::builder("bazarr")
            .get(
                "api",
                r"/api/(badges|episodes|episodes/(blacklist|history|wanted)|movies|movies/(blacklist|history|wanted|tags)|series|series/tags|history/stats|files|files/(sonarr|radarr)|subtitles/info|system/(announcements|health|jobs|languages|languages/profiles|logs|ping|releases|searches|settings|status|tasks))",
            )
            .build()
    }

    /// Jellyseerr and Overseerr. Explicit list: their library settings answer GET with a
    /// sync from the media server when asked to (`sync`, `enable`), and a few listings ask
    /// plex.tv or the media server on the caller's behalf; none of those are here.
    pub fn seerr() -> ReadAllowlist {
        ReadAllowlist::builder("seerr")
            .forbid_query("library sync", "sync|enable")
            .get("status", r"/api/v1/status(/appdata)?")
            .get(
                "settings",
                r"/api/v1/settings/(main|public|plex|jellyfin|radarr|sonarr|tautulli|network|discover|notifications/[a-z]+)",
            )
            .get("users", r"/api/v1/user(/[0-9]+(/(quota|settings/(main|permissions|notifications)))?)?")
            .get("requests", r"/api/v1/request(/count|/[0-9]+)?")
            .get("issues", r"/api/v1/issue(/count|/[0-9]+)?")
            .get("media", r"/api/v1/media")
            .get("blocklist", r"/api/v1/blacklist|/api/v1/blocklist")
            .build()
    }

    /// Tautulli: its API is one address whose `cmd` names the call; only the reads of watch
    /// history and statistics are let through.
    pub fn tautulli() -> ReadAllowlist {
        ReadAllowlist::builder("tautulli")
            .get_with_query(
                "api",
                r"/api/v2",
                "cmd",
                &[
                    "get_tautulli_info",
                    "get_server_info",
                    "get_history",
                    "get_user_watch_time_stats",
                    "get_item_watch_time_stats",
                    "get_item_user_stats",
                    "get_users",
                ],
                &[
                    "apikey",
                    "user_id",
                    "rating_key",
                    "grouping",
                    "length",
                    "start",
                    "media_type",
                    "query_days",
                    "order_column",
                    "order_dir",
                    "out_type",
                ],
            )
            .build()
    }

    pub fn qbittorrent() -> ReadAllowlist {
        ReadAllowlist::builder("qbittorrent")
            .post_auth("login", r"/api/v2/auth/login")
            .get("app", r"/api/v2/app/(version|webapiVersion|buildInfo|preferences|defaultSavePath)")
            .get(
                "torrents",
                r"/api/v2/torrents/(info|properties|trackers|webseeds|files|pieceStates|pieceHashes|categories|tags|count)",
            )
            .get("transfer", r"/api/v2/transfer/(info|speedLimitsMode|downloadLimit|uploadLimit)")
            .get("sync", r"/api/v2/sync/(maindata|torrentPeers)")
            .get("log", r"/api/v2/log/(main|peers)")
            .build()
    }

    pub fn sabnzbd() -> ReadAllowlist {
        ReadAllowlist::builder("sabnzbd")
            .get_with_query(
                "api",
                r"/(sabnzbd/)?api",
                "mode",
                &[
                    "version",
                    "auth",
                    "queue",
                    "history",
                    "get_config",
                    "fullstatus",
                    "get_cats",
                    "get_scripts",
                    "server_stats",
                    "warnings",
                    "status",
                ],
                // Everything else is refused. In particular `name` selects a sub-action
                // (delete, pause, purge, clear), `value`/`value2`/`del_files` ride on it, and
                // `calculate_performance` makes `fullstatus` run a disk and network benchmark.
                &[
                    "output",
                    "apikey",
                    "start",
                    "limit",
                    "cat",
                    "category",
                    "search",
                    "nzo_ids",
                    "failed_only",
                    "last_history_update",
                    "skip_dashboard",
                    "section",
                    "keyword",
                    "archive",
                ],
            )
            .build()
    }

    pub fn nzbget() -> ReadAllowlist {
        ReadAllowlist::builder("nzbget")
            .post_json_field(
                "jsonrpc",
                // This address and no other. NZBGet picks the protocol by the first part of the
                // address and reads an XML-RPC method out of the body as text, so a part of any
                // other name in front (`/xmlrpc/jsonrpc`) would run whatever the body names.
                // Credentials go in the header, never in the address.
                r"/jsonrpc",
                "method",
                &[
                    "version",
                    "status",
                    "listgroups",
                    "history",
                    "config",
                    "loadconfig",
                    "configtemplates",
                    "listfiles",
                    "log",
                    "loadlog",
                    "servervolumes",
                ],
                &["method", "params", "id", "jsonrpc", "version"],
            )
            .build()
    }

    pub fn transmission() -> ReadAllowlist {
        ReadAllowlist::builder("transmission")
            .post_json_field(
                "rpc",
                r"/(transmission/)?rpc",
                "method",
                &["session-get", "session-stats", "torrent-get", "free-space", "group-get"],
                &["method", "arguments", "tag", "jsonrpc", "id", "params"],
            )
            .build()
    }

    pub fn deluge() -> ReadAllowlist {
        ReadAllowlist::builder("deluge")
            .post_json_field(
                "json",
                r"/json",
                "method",
                &[
                    "auth.login",
                    "auth.check_session",
                    "web.connected",
                    "web.get_hosts",
                    "web.get_host_status",
                    "web.get_config",
                    "web.update_ui",
                    "web.get_torrent_status",
                    "web.get_torrent_files",
                    "core.get_config",
                    "core.get_config_value",
                    "core.get_torrents_status",
                    "core.get_torrent_status",
                    "core.get_enabled_plugins",
                    "core.get_available_plugins",
                    "core.get_session_status",
                    "core.get_free_space",
                    "core.get_libtorrent_version",
                    "label.get_labels",
                    "daemon.info",
                    "daemon.get_version",
                    "daemon.get_method_list",
                ],
                &["method", "params", "id"],
            )
            .build()
    }

    /// A Plex Media Server. Plex triggers scans, analysis and playback state over GET, so only
    /// named read paths are allowed.
    pub fn plex() -> ReadAllowlist {
        ReadAllowlist::builder("plex")
            // Plex starts metadata refreshes, media analysis and file checks from read URLs
            // when these parameters are present.
            .forbid_query(
                "starts background work",
                r"async.*|.*refresh.*|.*analy[sz].*|checkfiles|force|.*augment.*|includepreferences",
            )
            .get("root", r"/|/identity|/servers|/accounts(/\d+)?|/media/providers|/:/prefs")
            .get("sections", r"/library/sections/?|/library/sections/\d+")
            .get(
                "section contents",
                r"/library/sections/\d+/(all|recentlyAdded|newest|onDeck|unwatched|collections|collection|genre|year|decade|firstCharacter|albums|folder|sorts|filters)",
            )
            .get("library", r"/library/(all|recentlyAdded|onDeck)")
            .get("metadata", r"/library/metadata/[\d,]+(/(children|allLeaves|grandchildren|similar|related|extras|reviews))?")
            .get("artwork", r"/library/metadata/\d+/(thumb|art|banner|theme)(/\d+)?")
            .get("collections", r"/library/collections/\d+(/children)?")
            .get("playlists", r"/playlists(/\d+(/items)?)?")
            .get("sessions", r"/status/sessions(/history/all)?")
            .get("search", r"/hubs/search|/search")
            .build()
    }

    /// plex.tv account services reached with the user's Plex token.
    pub fn plex_tv() -> ReadAllowlist {
        ReadAllowlist::builder("plex.tv")
            .post_auth("pin login", r"/api/v2/pins")
            .get("pin status", r"/api/v2/pins/\d+")
            .get("account", r"/api/v2/(user|resources|friends|home/users|features|geoip|ping)")
            .get("legacy account", r"/api/(users|resources|servers(/[^/]+(/shared_servers)?)?)|/users/account(\.json)?|/pms/servers(\.xml)?")
            .get("webhooks", r"/api/v2/user/webhooks")
            .get("watchlist", r"/library/sections/watchlist/(all|released|unreleased)")
            .get("discover metadata", r"/library/metadata/[\w,]+(/(children|userState))?")
            .build()
    }

    /// Jellyfin and Emby (which also serves the same API under `/emby`).
    pub fn jellyfin() -> ReadAllowlist {
        ReadAllowlist::builder("jellyfin")
            .post_auth("login", r"(/emby)?/Users/AuthenticateByName")
            .post_auth("quick connect", r"(/emby)?/(QuickConnect/Initiate|Users/AuthenticateWithQuickConnect)")
            .get("quick connect status", r"(/emby)?/QuickConnect/(Connect|Enabled)")
            .get("user picture", r"(/emby)?/Users/[0-9a-f-]+/Images/Primary")
            .get("system", r"(/emby)?/System/(Info(/Public)?|Ping|Endpoint)")
            .get("users", r"(/emby)?/Users(/Me|/Public|/Query|/[0-9a-f-]+)?")
            .get(
                "user items",
                r"(/emby)?/Users/[0-9a-f-]+/(Views|Items(/Latest|/Resume|/[0-9a-f-]+)?|GroupingOptions)",
            )
            .get("items", r"(/emby)?/Items(/Counts|/Filters2?|/[0-9a-f-]+(/(Ancestors|Similar|ThemeMedia|ExternalIdInfos))?)?")
            .get("user data", r"(/emby)?/UserItems/[0-9a-f-]+/UserData|(/emby)?/UserViews")
            .get("library", r"(/emby)?/Library/(VirtualFolders(/Query)?|MediaFolders|PhysicalPaths|SelectableMediaFolders)")
            .get("shows", r"(/emby)?/Shows/([0-9a-f-]+/(Seasons|Episodes)|NextUp|Upcoming)")
            .get("browse", r"(/emby)?/(Artists(/AlbumArtists|/[^/]+)?|Genres|MusicGenres|Studios|Persons|Years|Search/Hints)")
            .get("artwork", r"(/emby)?/Items/[0-9a-f-]+/Images(/\w+(/\d+)?)?")
            .build()
    }
}
