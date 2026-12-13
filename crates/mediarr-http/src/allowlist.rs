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
    /// GET or HEAD where a query parameter selects the operation.
    GetWithQuery {
        path: Regex,
        param: &'static str,
        allowed: &'static [&'static str],
        forbidden: &'static [&'static str],
    },
    /// POST with a JSON object body whose string field selects the operation (JSON-RPC style).
    PostJsonField { path: Regex, field: &'static str, allowed: &'static [&'static str] },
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
    rules: Vec<Rule>,
}

/// A request reduced to what rules can inspect. `path` is relative to the service base path.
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
}

fn anchored(pattern: &str) -> Regex {
    Regex::new(&format!("^(?:{pattern})$"))
        .unwrap_or_else(|e| panic!("invalid allowlist pattern {pattern:?}: {e}"))
}

impl ReadAllowlist {
    pub fn builder(name: &'static str) -> Builder {
        Builder { list: ReadAllowlist { name, deny: Vec::new(), rules: Vec::new() } }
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
        let is_get = c.method == Method::GET || c.method == Method::HEAD;
        let is_post = c.method == Method::POST;
        for rule in &self.rules {
            match &rule.matcher {
                Matcher::Get { path } => {
                    if is_get && path.is_match(c.path) {
                        return Ok(Allowed { rule: rule.name, access: Access::Read });
                    }
                }
                Matcher::GetWithQuery { path, param, allowed, forbidden } => {
                    if !(is_get && path.is_match(c.path)) {
                        continue;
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
                    if let Some((k, _)) =
                        c.query.iter().find(|(k, _)| forbidden.iter().any(|f| k.eq_ignore_ascii_case(f)))
                    {
                        return Err(format!("query parameter `{k}` turns `{param}={value}` into a mutation"));
                    }
                    return Ok(Allowed { rule: rule.name, access: Access::Read });
                }
                Matcher::PostJsonField { path, field, allowed } => {
                    if !(is_post && path.is_match(c.path)) {
                        continue;
                    }
                    let Some(body) = c.body else {
                        return Err("request body is required to classify this call".into());
                    };
                    let json: serde_json::Value =
                        serde_json::from_slice(body).map_err(|_| "request body is not JSON".to_string())?;
                    // A JSON-RPC batch would let a mutation ride along with a read.
                    let Some(obj) = json.as_object() else {
                        return Err("request body must be a single JSON object".into());
                    };
                    let Some(value) = obj.get(*field).and_then(|v| v.as_str()) else {
                        return Err(format!("request body has no string `{field}`"));
                    };
                    if !allowed.contains(&value) {
                        return Err(format!("`{field}: {value}` is not a read operation"));
                    }
                    let access = if value.contains("auth") || value.contains("login") {
                        Access::Auth
                    } else {
                        Access::Read
                    };
                    return Ok(Allowed { rule: rule.name, access });
                }
                Matcher::PostAuth { path } => {
                    if is_post && path.is_match(c.path) {
                        return Ok(Allowed { rule: rule.name, access: Access::Auth });
                    }
                }
            }
        }
        Err(format!("{} {} is not on the {} read allowlist", c.method, c.path, self.name))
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

    pub fn get_with_query(
        mut self,
        name: &'static str,
        path: &str,
        param: &'static str,
        allowed: &'static [&'static str],
        forbidden: &'static [&'static str],
    ) -> Self {
        self.list.rules.push(Rule {
            name,
            matcher: Matcher::GetWithQuery { path: anchored(path), param, allowed, forbidden },
        });
        self
    }

    pub fn post_json_field(
        mut self,
        name: &'static str,
        path: &str,
        field: &'static str,
        allowed: &'static [&'static str],
    ) -> Self {
        self.list
            .rules
            .push(Rule { name, matcher: Matcher::PostJsonField { path: anchored(path), field, allowed } });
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

    /// Sonarr, Radarr, Lidarr. GET under `/api` is a read, except interactive release search,
    /// which sends queries out through the user's indexers.
    pub fn arr() -> ReadAllowlist {
        ReadAllowlist::builder("arr")
            .deny("interactive release search queries real indexers", r"/api/v\d+/release(/.*)?")
            .deny("indexer feed proxy", r"/api/v\d+/indexer/\d+/(newznab|download)(/.*)?")
            .get("api", r"/api(/v\d+)?(/.*)?")
            .get("feed", r"/feed/v\d+/calendar/[\w.]+")
            .get("ping", r"/ping")
            .get("artwork", r"/MediaCover(Proxy)?/.*")
            .build()
    }

    /// Prowlarr. As `arr`, and additionally no searches: Prowlarr records every query in its history
    /// and spends the user's indexer API quota.
    pub fn prowlarr() -> ReadAllowlist {
        ReadAllowlist::builder("prowlarr")
            .deny("search is recorded in history and queries real indexers", r"/api/v\d+/search(/.*)?")
            .deny("indexer feed proxy", r"/api/v\d+/indexer/\d+/(newznab|download)(/.*)?")
            .deny("indexer feed proxy", r"/\d+/(api|download)(/.*)?")
            .get("api", r"/api(/v\d+)?(/.*)?")
            .get("ping", r"/ping")
            .build()
    }

    /// Bazarr. Explicit list: several Bazarr GET handlers write configuration or query providers.
    pub fn bazarr() -> ReadAllowlist {
        ReadAllowlist::builder("bazarr")
            .get(
                "api",
                r"/api/(badges|episodes|episodes/(blacklist|history|wanted)|movies|movies/(blacklist|history|wanted|tags)|series|series/tags|history/stats|providers|files|files/(sonarr|radarr)|subtitles/info|system/(announcements|backups|health|jobs|languages|languages/profiles|logs|ping|releases|searches|settings|status|tasks))",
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
                // `name` selects a sub-action (delete, pause, purge, clear...); `value` and `search`
                // deletions ride on it. Reads never need it.
                &["name", "value", "value2", "del_files"],
            )
            .build()
    }

    pub fn nzbget() -> ReadAllowlist {
        ReadAllowlist::builder("nzbget")
            .post_json_field(
                "jsonrpc",
                r"/([^/]+/)?jsonrpc",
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
            )
            .build()
    }

    /// A Plex Media Server. Plex triggers scans, analysis and playback state over GET, so only
    /// named read paths are allowed.
    pub fn plex() -> ReadAllowlist {
        ReadAllowlist::builder("plex")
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
            .get("account", r"/api/v2/(user|resources|friends|home/users|features|geoip)")
            .get("legacy account", r"/api/(users|resources|servers(/[^/]+(/shared_servers)?)?)|/users/account(\.json)?|/pms/servers(\.xml)?")
            .get("watchlist", r"/library/sections/watchlist/(all|released|unreleased)")
            .get("discover metadata", r"/library/metadata/[\w,]+(/(children|userState))?")
            .build()
    }

    /// Jellyfin and Emby (which also serves the same API under `/emby`).
    pub fn jellyfin() -> ReadAllowlist {
        ReadAllowlist::builder("jellyfin")
            .post_auth("login", r"(?i)(/emby)?/Users/AuthenticateByName")
            .get("system", r"(?i)(/emby)?/System/(Info(/Public)?|Ping|Endpoint)")
            .get("users", r"(?i)(/emby)?/Users(/Me|/Public|/Query|/[0-9a-f-]+)?")
            .get(
                "user items",
                r"(?i)(/emby)?/Users/[0-9a-f-]+/(Views|Items(/Latest|/Resume|/[0-9a-f-]+)?|GroupingOptions)",
            )
            .get("items", r"(?i)(/emby)?/Items(/Counts|/Filters2?|/[0-9a-f-]+(/(Ancestors|Similar|ThemeMedia|ExternalIdInfos))?)?")
            .get("user data", r"(?i)(/emby)?/UserItems/[0-9a-f-]+/UserData|(/emby)?/UserViews")
            .get("library", r"(?i)(/emby)?/Library/(VirtualFolders(/Query)?|MediaFolders|PhysicalPaths|SelectableMediaFolders)")
            .get("shows", r"(?i)(/emby)?/Shows/([0-9a-f-]+/(Seasons|Episodes)|NextUp|Upcoming)")
            .get("browse", r"(?i)(/emby)?/(Artists(/AlbumArtists|/[^/]+)?|Genres|MusicGenres|Studios|Persons|Years|Search/Hints)")
            .get("artwork", r"(?i)(/emby)?/Items/[0-9a-f-]+/Images(/\w+(/\d+)?)?")
            .build()
    }
}
