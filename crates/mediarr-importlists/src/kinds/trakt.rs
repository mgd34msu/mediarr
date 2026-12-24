//! The lists of Trakt: a user's list, a user's watchlist, watched or collected movies, the
//! popular, trending and other charts with filters, and smart lists.
//!
//! Upstream signs in through a Servarr host that holds Radarr's Trakt application. Mediarr
//! does not: the user registers an application at Trakt (https://trakt.tv/oauth/applications)
//! and enters its client id and secret, and the sign-in is Trakt's device code flow, made
//! directly with Trakt. The tokens it gives are kept in the list's settings and renewed from
//! the refresh token before they run out, as upstream does.

use mediarr_core::text::fold;
use serde_json::{Map, Value, json};

use super::signin::{self, Renewal, tokens_of};
use super::util::{int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://api.trakt.tv";
const INFO: &str = "https://trakt.tv";
/// How long an access token is good when Trakt does not say: a day, in seconds.
const LIFETIME: i64 = 24 * 3600;

fn common(auth_required_help: &str) -> Vec<Field> {
    vec![
        Field::text(
            "clientId",
            "Client ID",
            "The client id of an application you registered at trakt.tv/oauth/applications.",
            "",
        )
        .required(),
        Field::password(
            "clientSecret",
            "Client secret",
            "The client secret of that application. Needed to sign in and to renew the sign-in.",
        ),
        Field::kept("accessToken", "Access Token", true),
        Field::kept("refreshToken", "Refresh Token", true),
        Field::kept("expires", "Expires", false),
        Field::kept("authUser", "Auth User", false),
        Field::number("limit", "Limit", "The most titles to read from the list.", 1..=1000, 100).advanced(),
        Field::sign_in("Authenticate with Trakt", auth_required_help),
    ]
}

const SIGN_IN_HELP: &str =
    "Shows a code to enter at trakt.tv/activate. Needed for private lists and for your own watchlist.";

pub const LIST: Implementation = Implementation {
    id: "TraktListImport",
    name: "Trakt List",
    description: "The movies of a Trakt list.",
    info_url: INFO,
    list_type: ListType::Trakt,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        let mut fields = vec![
            Field::text("username", "Username", "Username of the owner of the list.", "").required(),
            Field::text(
                "listname",
                "List name",
                "Name of the list. The list must be public, or you must have access to it.",
                "",
            )
            .required(),
        ];
        fields.extend(common(SIGN_IN_HELP));
        fields
    },
    source: || Box::new(Trakt(Variant::List)),
};

pub const USER: Implementation = Implementation {
    id: "TraktUserImport",
    name: "Trakt User",
    description: "The watchlist, the watched or the collected movies of a Trakt user.",
    info_url: INFO,
    list_type: ListType::Trakt,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        let mut fields = vec![
            Field::select(
                "traktListType",
                "List type",
                "The kind of list to import from.",
                &[("watchlist", "Watchlist"), ("watched", "Watched"), ("collection", "Collection")],
                "watchlist",
            ),
            Field::select(
                "traktWatchSorting",
                "Watchlist sorting",
                "How the watchlist is sorted (only matters when the number of titles is limited).",
                &[("rank", "Rank"), ("added", "Added"), ("title", "Title"), ("released", "Released")],
                "rank",
            ),
            Field::text(
                "username",
                "Username",
                "The user whose list is read. Left empty it is the user who signed in.",
                "",
            ),
        ];
        fields.extend(common(SIGN_IN_HELP));
        fields
    },
    source: || Box::new(Trakt(Variant::User)),
};

pub const POPULAR: Implementation = Implementation {
    id: "TraktPopularImport",
    name: "Trakt Popular List",
    description: "Trending, popular, anticipated, box office, most watched and most recommended movies on Trakt.",
    info_url: INFO,
    list_type: ListType::Trakt,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        let mut fields = vec![
            Field::select(
                "traktListType",
                "List type",
                "The kind of list to import from.",
                &[
                    ("trending", "Trending movies"),
                    ("popular", "Popular movies"),
                    ("anticipated", "Top anticipated movies"),
                    ("boxoffice", "Top box office movies"),
                    ("watchedWeekly", "Top watched movies by week"),
                    ("watchedMonthly", "Top watched movies by month"),
                    ("watchedAll", "Top watched movies of all time"),
                    ("recommendedWeekly", "Recommended movies by week"),
                    ("recommendedMonthly", "Recommended movies by month"),
                    ("recommendedAll", "Recommended movies of all time"),
                ],
                "popular",
            ),
            Field::text(
                "rating",
                "Rating",
                "Filter movies by a rating range of 0-100, for example 75-100.",
                "0-100",
            ),
            Field::text(
                "certification",
                "Certification",
                "Filter by certifications, separated by commas: NR, G, PG, PG-13, R, NC-17 for movies, NR, TV-Y, TV-Y7, TV-G, TV-PG, TV-14, TV-MA for series. As it is set at first, it lets every series through.",
                "NR,G,PG,PG-13,R,NC-17",
            ),
            Field::text("genres", "Genres", "Filter movies by Trakt genre slugs, separated by commas.", ""),
            Field::text(
                "years",
                "Years",
                "Filter movies by a year or a range of years, for example 2015-2020.",
                "",
            ),
            Field::text(
                "traktAdditionalParameters",
                "Additional parameters",
                "Further Trakt query parameters, starting with & (for example &languages=en).",
                "",
            )
            .advanced(),
        ];
        fields.extend(common("Optional for these lists: signing in lets Trakt apply your own settings."));
        fields
    },
    source: || Box::new(Trakt(Variant::Popular)),
};

pub const SMART: Implementation = Implementation {
    id: "TraktSmartListImport",
    name: "Trakt Smart List",
    description: "The movies of a Trakt smart list.",
    info_url: INFO,
    list_type: ListType::Trakt,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        let mut fields = vec![
            Field::text(
                "smartListId",
                "Smart list",
                "The address of the smart list on trakt.tv, or its slug.",
                "",
            )
            .required(),
        ];
        fields.extend(common(SIGN_IN_HELP));
        fields
    },
    source: || Box::new(Trakt(Variant::Smart)),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    List,
    User,
    Popular,
    Smart,
}

struct Trakt(Variant);

/// A list name as Trakt writes it in an address: letters lose their accents, other characters
/// than letters, digits and underscores become a dash, dashes are not repeated or kept at the
/// ends.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in fold(name.trim()).chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out
}

/// The slug of a smart list given as an address or as the slug.
fn smart_slug(text: &str) -> String {
    text.trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

fn headers<'a>(client_id: &'a str, bearer: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut headers =
        vec![("trakt-api-version", "2"), ("trakt-api-key", client_id), ("content-type", "application/json")];
    if !bearer.is_empty() {
        headers.push(("authorization", bearer));
    }
    headers
}

/// The certifications a movie and a series can have.
const MOVIE_CERTIFICATIONS: [&str; 6] = ["NR", "G", "PG", "PG-13", "R", "NC-17"];
const SERIES_CERTIFICATIONS: [&str; 7] = ["NR", "TV-Y", "TV-Y7", "TV-G", "TV-PG", "TV-14", "TV-MA"];

/// The certifications a chart is filtered by, as Trakt writes them; none to not filter it.
/// The setting starts with all those of movies. Hardly any series has one, so for series
/// that means no filter.
fn certifications(s: &Value, kind: ListKind) -> String {
    let given: Vec<String> = text(s, "certification")
        .split(',')
        .map(|c| c.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    if kind == ListKind::Series
        && given.len() == MOVIE_CERTIFICATIONS.len()
        && MOVIE_CERTIFICATIONS.iter().all(|c| given.iter().any(|g| g == c))
    {
        return String::new();
    }
    given.join(",").to_lowercase()
}

/// How many titles are asked for.
fn limit_of(s: &Value) -> i64 {
    crate::fields::number(s, "limit").clamp(1, 1000)
}

/// The sign-in at Trakt.
struct SignIn;

#[async_trait::async_trait]
impl Renewal for SignIn {
    async fn renew(&self, cx: &Context, s: &Value) -> Result<Option<Map<String, Value>>> {
        let (client_id, secret) = (text(s, "clientId"), text(s, "clientSecret"));
        if secret.is_empty() {
            return Ok(None);
        }
        let body = json!({
            "refresh_token": text(s, "refreshToken"),
            "client_id": client_id,
            "client_secret": secret,
            "redirect_uri": "urn:ietf:wg:oauth:2.0:oob",
            "grant_type": "refresh_token",
        });
        let (status, answer) =
            cx.post_json(&format!("{API}/oauth/token"), &headers(client_id, ""), &body).await?;
        if !status.is_success() {
            tracing::warn!(list = %cx.name, %status, "Trakt did not renew the access token");
            return Ok(None);
        }
        Ok(tokens_of(&answer, LIFETIME))
    }
}

impl Trakt {
    fn path(&self, s: &Value, kind: ListKind) -> String {
        let limit = limit_of(s);
        let segment = kind.segment();
        match self.0 {
            Variant::List => format!(
                "users/{}/lists/{}/items/{segment}?limit={limit}",
                text(s, "username"),
                slug(text(s, "listname"))
            ),
            Variant::Smart => {
                format!("smart-lists/{}/items/{segment}?limit={limit}", smart_slug(text(s, "smartListId")))
            }
            Variant::User => {
                let user =
                    if text(s, "username").is_empty() { text(s, "authUser") } else { text(s, "username") };
                match text(s, "traktListType") {
                    "watched" => format!("users/{user}/watched/{segment}?limit={limit}"),
                    "collection" => format!("users/{user}/collection/{segment}?limit={limit}"),
                    _ => {
                        let sorting = match text(s, "traktWatchSorting") {
                            "added" => "added",
                            "title" => "title",
                            "released" => "released",
                            _ => "rank",
                        };
                        format!("users/{user}/watchlist/{segment}/{sorting}?limit={limit}")
                    }
                }
            }
            Variant::Popular => {
                let chart = match text(s, "traktListType") {
                    "trending" => "trending",
                    "anticipated" => "anticipated",
                    // Trakt has no box office of shows.
                    "boxoffice" if kind == ListKind::Movie => "boxoffice",
                    "watchedWeekly" => "watched/weekly",
                    "watchedMonthly" => "watched/monthly",
                    "watchedAll" => "watched/all",
                    "recommendedWeekly" => "recommended/weekly",
                    "recommendedMonthly" => "recommended/monthly",
                    "recommendedAll" => "recommended/all",
                    _ => "popular",
                };
                let mut query = String::new();
                for (name, value) in [
                    ("years", text(s, "years").to_string()),
                    ("genres", text(s, "genres").to_lowercase()),
                    ("ratings", text(s, "rating").to_string()),
                    ("certifications", certifications(s, kind)),
                ] {
                    if !value.is_empty() {
                        query.push_str(&format!(
                            "&{name}={}",
                            url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()
                        ));
                    }
                }
                format!("{segment}/{chart}?limit={limit}{query}{}", text(s, "traktAdditionalParameters"))
            }
        }
    }
}

/// The titles of a Trakt answer: entries holding a `movie` (a `show`), or the titles
/// themselves.
fn parse(answer: &Value, kind: ListKind) -> Vec<ListItem> {
    let key = if kind == ListKind::Series { "show" } else { "movie" };
    answer
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let movie = if entry[key].is_object() { &entry[key] } else { entry };
                    let ids = &movie["ids"];
                    if !ids.is_object() {
                        return None;
                    }
                    let item = ListItem {
                        tmdb_id: int(&ids["tmdb"]).filter(|id| *id > 0),
                        imdb_id: Some(string(&ids["imdb"])).filter(|id| !id.is_empty()),
                        title: string(&movie["title"]),
                        year: int(&movie["year"]).map(|y| y as i32),
                        ..ListItem::default()
                    }
                    .with("tvdb", int(&ids["tvdb"]))
                    .with("trakt", int(&ids["trakt"]).filter(|_| kind == ListKind::Series));
                    item.is_valid().then_some(item)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[async_trait::async_trait]
impl Source for Trakt {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let limit = crate::fields::number(s, "limit");
        if limit < 1 {
            out.push(("limit".to_string(), "Must be integer greater than 0".to_string()));
        }
        match self.0 {
            Variant::List => {
                if text(s, "username").is_empty() {
                    out.push(("username".into(), "must not be empty".into()));
                }
                if text(s, "listname").is_empty() {
                    out.push(("listname".into(), "must not be empty".into()));
                }
            }
            Variant::User => {
                if text(s, "username").is_empty() && text(s, "authUser").is_empty() {
                    out.push(("username".into(), "Enter a username, or sign in to Trakt".into()));
                }
            }
            Variant::Smart => {
                let slug = smart_slug(text(s, "smartListId"));
                if slug.is_empty()
                    || !slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                {
                    out.push((
                        "smartListId".into(),
                        "Must be the address or the slug of a Trakt smart list".into(),
                    ));
                }
            }
            Variant::Popular => {
                let rating = text(s, "rating");
                if !rating.is_empty()
                    && !rating
                        .split_once('-')
                        .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok())
                {
                    out.push(("rating".into(), "Not a valid rating".into()));
                }
                let years = text(s, "years");
                if !years.is_empty() && !years.split('-').all(|y| y.parse::<u32>().is_ok()) {
                    out.push(("years".into(), "Not a valid year or range of years".into()));
                }
                let certification = text(s, "certification");
                if !certification.is_empty()
                    && !certification.split(',').all(|c| {
                        MOVIE_CERTIFICATIONS
                            .iter()
                            .chain(&SERIES_CERTIFICATIONS)
                            .any(|k| k.eq_ignore_ascii_case(c.trim()))
                    })
                {
                    out.push(("certification".into(), "Not a valid certification".into()));
                }
            }
        }
        if text(s, "clientId").is_empty() {
            out.push(("clientId".into(), "must not be empty".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let (s, _) = &signin::current(cx, s, SignIn).await?;
        let access = text(s, "accessToken");
        let bearer = if access.is_empty() { String::new() } else { format!("Bearer {access}") };
        let url = format!("{API}/{}", self.path(s, cx.kind));
        let answer = cx.json(&url, &headers(text(s, "clientId"), &bearer)).await?;
        if !answer.is_array() {
            return Err(Error::fetch("Trakt did not answer with a list"));
        }
        // As many entries as were asked for: the list likely has more. A chart has no end.
        let limit = limit_of(s);
        let full = self.0 != Variant::Popular
            && answer.as_array().is_some_and(|entries| i64::try_from(entries.len()) == Ok(limit));
        Ok(Fetched {
            items: parse(&answer, cx.kind),
            incomplete: full.then(|| format!("only {limit} of its titles are read, the limit set for it")),
            ..Fetched::default()
        })
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, query: &Value) -> Result<ActionOutcome> {
        let client_id = text(s, "clientId");
        if client_id.is_empty() {
            return Err(Error::invalid("enter the client ID of your Trakt application first"));
        }
        match name {
            "startAuth" => {
                let (status, answer) = cx
                    .post_json(
                        &format!("{API}/oauth/device/code"),
                        &headers(client_id, ""),
                        &json!({ "client_id": client_id }),
                    )
                    .await?;
                if !status.is_success() {
                    return Err(Error::fetch(format!(
                        "Trakt refused to start the sign-in ({status}); check the client ID"
                    )));
                }
                Ok(ActionOutcome::data(json!({
                    "deviceCode": string(&answer["device_code"]),
                    "userCode": string(&answer["user_code"]),
                    "url": string(&answer["verification_url"]),
                    "interval": int(&answer["interval"]).unwrap_or(5),
                    "expiresIn": int(&answer["expires_in"]).unwrap_or(600),
                })))
            }
            "finishAuth" => {
                let secret = text(s, "clientSecret");
                if secret.is_empty() {
                    return Err(Error::invalid("enter the client secret of your Trakt application first"));
                }
                let code = string(&query["deviceCode"]);
                if code.is_empty() {
                    return Err(Error::invalid("deviceCode is required"));
                }
                let (status, answer) = cx
                    .post_json(
                        &format!("{API}/oauth/device/token"),
                        &headers(client_id, ""),
                        &json!({ "code": code, "client_id": client_id, "client_secret": secret }),
                    )
                    .await?;
                match status.as_u16() {
                    200 => {
                        let access = string(&answer["access_token"]);
                        let bearer = format!("Bearer {access}");
                        let user = cx
                            .json(&format!("{API}/users/settings"), &headers(client_id, &bearer))
                            .await
                            .map(|v| string(&v["user"]["ids"]["slug"]))
                            .unwrap_or_default();
                        let mut settings = tokens_of(&answer, LIFETIME)
                            .ok_or_else(|| Error::fetch("Trakt gave no access token"))?;
                        settings.insert("authUser".into(), user.into());
                        Ok(ActionOutcome::signed_in(settings))
                    }
                    400 | 429 => Ok(ActionOutcome::pending(
                        json!({ "message": "waiting for you to enter the code at Trakt" }),
                    )),
                    404 => Err(Error::invalid("Trakt does not know that code; start the sign-in again")),
                    409 => Err(Error::invalid("that code was already used; start the sign-in again")),
                    410 => Err(Error::invalid("the code expired; start the sign-in again")),
                    418 => Err(Error::invalid("the sign-in was denied at Trakt")),
                    // Asking again cannot help; a fault at Trakt can pass.
                    _ if status.is_client_error() => Err(Error::invalid(format!(
                        "Trakt refused the sign-in ({status}); check the client ID and the client secret"
                    ))),
                    other => Err(Error::fetch(format!("Trakt answered the sign-in with {other}"))),
                }
            }
            other => Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        }
    }
}
