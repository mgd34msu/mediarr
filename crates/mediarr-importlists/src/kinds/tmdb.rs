//! The lists of TMDb: a list, an account's lists, a person's credits, a company's, a
//! keyword's, and the popular, top rated and in-theaters lists with filters.
//!
//! Every request goes through the metadata gateway's TMDB provider (see
//! [`mediarr_metadata::Gateway::provider_json`]): signed with the key the user entered under
//! Settings > Metadata, held to TMDB's rate limit, and never with a key of Mediarr's own.
//! TMDb's lists (`/4/list`) and the account sign-in need the API read access token rather than
//! the short API key. An account's lists are read with the account's own access token, which
//! the sign-in below stores in the list's settings.

use chrono::{Months, Utc};
use mediarr_metadata::fetch::Mode;
use serde_json::{Value, json};

use super::util::{int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, flag, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://api.themoviedb.org";
const PROVIDER: &str = "tmdb";
/// TMDb does not serve pages beyond this.
const LAST_PAGE: i64 = 500;
const INFO: &str = "https://www.themoviedb.org";

pub const LIST: Implementation = Implementation {
    id: "TMDbListImport",
    name: "TMDb List",
    description: "The movies of a public list on TMDb.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || vec![Field::text("listId", "List ID", "TMDb id of the list to follow.", "").required()],
    source: || Box::new(Tmdb(Variant::List)),
};

pub const USER: Implementation = Implementation {
    id: "TMDbUserImport",
    name: "TMDb User",
    description: "The watchlist, recommendations, rated or favorite movies of a TMDb account.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::kept("accountId", "Account Id", false),
            Field::kept("accessToken", "Access Token", true),
            Field::select(
                "listType",
                "List type",
                "Type of list you are seeking to import from.",
                &[
                    ("watchlist", "Watchlist"),
                    ("recommendations", "Recommendations"),
                    ("rated", "Rated"),
                    ("favorite", "Favorite"),
                ],
                "watchlist",
            ),
            Field::sign_in(
                "Authenticate with TMDb",
                "Needs the API read access token entered under Settings > Metadata. You approve the sign-in on themoviedb.org.",
            ),
        ]
    },
    source: || Box::new(Tmdb(Variant::User)),
};

pub const PERSON: Implementation = Implementation {
    id: "TMDbPersonImport",
    name: "TMDb Person",
    description: "The movies a person on TMDb took part in.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::text("personId", "Person ID", "TMDb id of the person to follow.", "").required(),
            Field::checkbox("personCast", "Person cast", "Include cast credits.", true),
            Field::checkbox(
                "personCastDirector",
                "Person director credits",
                "Include director credits.",
                false,
            ),
            Field::checkbox(
                "personCastProducer",
                "Person producer credits",
                "Include producer credits.",
                false,
            ),
            Field::checkbox("personCastSound", "Person sound credits", "Include sound credits.", false),
            Field::checkbox("personCastWriting", "Person writing credits", "Include writing credits.", false),
        ]
    },
    source: || Box::new(Tmdb(Variant::Person)),
};

pub const COMPANY: Implementation = Implementation {
    id: "TMDbCompanyImport",
    name: "TMDb Company",
    description: "The movies of a production company on TMDb.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        vec![Field::text("companyId", "Company ID", "TMDb id of the company to follow.", "").required()]
    },
    source: || Box::new(Tmdb(Variant::Company)),
};

pub const KEYWORD: Implementation = Implementation {
    id: "TMDbKeywordImport",
    name: "TMDb Keyword",
    description: "The movies tagged with a keyword on TMDb.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        vec![Field::text("keywordId", "Keyword ID", "TMDb id of the keyword to follow.", "").required()]
    },
    source: || Box::new(Tmdb(Variant::Keyword)),
};

/// The languages TMDb filters by (upstream `TMDbLanguageCodes`).
const LANGUAGES: &[(&str, &str)] = &[
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("hu", "Hungarian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("no", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("tr", "Turkish"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("hi", "Hindi"),
    ("bn", "Bengali"),
    ("ro", "Romanian"),
    ("mk", "Macedonian"),
    ("sl", "Slovenian"),
    ("ml", "Malayalam"),
    ("kn", "Kannada"),
    ("sq", "Albanian"),
    ("af", "Afrikaans"),
    ("mr", "Marathi"),
    ("tl", "Tagalog"),
    ("ur", "Urdu"),
    ("rm", "Raeto-Romance"),
    ("mn", "Mongolian"),
    ("ka", "Georgian"),
    ("ga", "Irish"),
];

pub const POPULAR: Implementation = Implementation {
    id: "TMDbPopularImport",
    name: "TMDb Popular",
    description: "Movies in theaters, popular, top rated or upcoming on TMDb, narrowed by filters.",
    info_url: INFO,
    list_type: ListType::Tmdb,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        let mut languages = vec![("", "Any")];
        languages.extend_from_slice(LANGUAGES);
        vec![
            Field::select(
                "tmdbListType",
                "List type",
                "Type of list you are seeking to import from.",
                &[
                    ("theaters", "In theaters"),
                    ("popular", "Popular"),
                    ("top", "Top rated"),
                    ("upcoming", "Upcoming"),
                ],
                "popular",
            ),
            Field::text("minVoteAverage", "Minimum vote average", "Filter movies by votes (0.0-10.0).", "5"),
            Field::text("minVotes", "Minimum number of votes", "Filter movies by number of votes.", "1"),
            Field::text(
                "certification",
                "Certification",
                "Filter movies by a single certification (NR, G, PG, PG-13, R, NC-17).",
                "",
            ),
            Field::text(
                "includeGenreIds",
                "Include genre ids",
                "Filter movies by TMDb genre ids (comma separated).",
                "",
            ),
            Field::text(
                "excludeGenreIds",
                "Exclude genre ids",
                "Filter movies by TMDb genre ids (comma separated).",
                "",
            ),
            Field::text(
                "includeCompanyIds",
                "Include company ids",
                "Filter movies by TMDb company ids (comma separated).",
                "",
            ),
            Field::text(
                "excludeCompanyIds",
                "Exclude company ids",
                "Filter movies by TMDb company ids (comma separated).",
                "",
            ),
            Field::select(
                "languageCode",
                "Original language",
                "Filter by original language.",
                &languages,
                "",
            ),
        ]
    },
    source: || Box::new(Tmdb(Variant::Popular)),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    List,
    User,
    Person,
    Company,
    Keyword,
    Popular,
}

struct Tmdb(Variant);

fn is_id(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit())
}

fn year_of(date: &str) -> Option<i32> {
    date.get(..4).and_then(|y| y.parse().ok())
}

/// The movies of one page of results.
fn movies_of(page: &Value, only_dated: bool, only_movies: bool) -> Vec<ListItem> {
    page["results"]
        .as_array()
        .map(|results| {
            results
                .iter()
                .filter(|m| !only_movies || m["media_type"].as_str() == Some("movie"))
                .filter(|m| !only_dated || !string(&m["release_date"]).is_empty())
                .filter_map(|m| {
                    let date = string(&m["release_date"]);
                    ListItem::tmdb(int(&m["id"]).unwrap_or(0), &string(&m["title"]), year_of(&date))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A comma or pipe separated list of numbers.
fn ids_list(text: &str) -> bool {
    let mut rest = text;
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        rest = &rest[digits..];
        match rest.chars().next() {
            None => return true,
            Some(',' | '|') => rest = &rest[1..],
            Some(_) => return false,
        }
    }
}

impl Tmdb {
    async fn get(
        cx: &Context,
        path: &str,
        query: &[(&str, &str)],
        user_token: Option<&str>,
        mode: Mode,
    ) -> Result<Value> {
        let address = format!("{API}/{path}");
        let bearer = user_token.map(|t| format!("Bearer {t}"));
        let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("authorization", b.as_str())).collect();
        Ok(cx.gateway()?.provider_json(PROVIDER, &address, query, &[], &headers, mode).await?)
    }

    /// The pages of a paged answer: the first `last` when given, else every one until there
    /// are as many titles as are read.
    async fn pages(
        cx: &Context,
        path: &str,
        query: &[(&str, &str)],
        user_token: Option<&str>,
        last: Option<i64>,
        only_dated: bool,
        only_movies: bool,
    ) -> Result<Fetched> {
        let mut items: Vec<ListItem> = Vec::new();
        let mut page = 1_i64;
        let more = loop {
            let number = page.to_string();
            let mut q: Vec<(&str, &str)> = query.to_vec();
            q.push(("page", &number));
            let answer = Self::get(cx, path, &q, user_token, Mode::Refresh).await?;
            items.extend(movies_of(&answer, only_dated, only_movies));
            let total = int(&answer["total_pages"]).unwrap_or(1);
            let wanted = last.unwrap_or(total).min(total);
            if page >= wanted.min(LAST_PAGE) || items.len() >= MAX_ITEMS {
                break page < wanted;
            }
            page += 1;
        };
        Ok(Fetched::paged(items, more))
    }
}

#[async_trait::async_trait]
impl Source for Tmdb {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let must_be_id = |key: &str, out: &mut Vec<(String, String)>| {
            if !is_id(text(s, key)) {
                out.push((key.to_string(), "must be a TMDb id (a number)".to_string()));
            }
        };
        match self.0 {
            Variant::List => must_be_id("listId", &mut out),
            Variant::Company => must_be_id("companyId", &mut out),
            Variant::Keyword => must_be_id("keywordId", &mut out),
            Variant::Person => {
                must_be_id("personId", &mut out);
                let any = [
                    "personCast",
                    "personCastDirector",
                    "personCastProducer",
                    "personCastSound",
                    "personCastWriting",
                ]
                .iter()
                .any(|k| flag(s, k));
                if !any {
                    out.push(("personCast".into(), "Must select one credit type option".into()));
                }
            }
            Variant::User => {
                if text(s, "accessToken").is_empty() || text(s, "accountId").is_empty() {
                    out.push(("signIn".into(), "Must authenticate with TMDb".into()));
                }
            }
            Variant::Popular => {
                let average = text(s, "minVoteAverage");
                if !average.is_empty() && !average.parse::<f64>().is_ok_and(|a| (0.0..=10.0).contains(&a)) {
                    out.push((
                        "minVoteAverage".into(),
                        "Minimum vote average must be between 0 and 10".into(),
                    ));
                }
                let votes = text(s, "minVotes");
                if !votes.is_empty() && !is_id(votes) {
                    out.push(("minVotes".into(), "Minimum votes must be greater than 0".into()));
                }
                let certification = text(s, "certification");
                if !certification.is_empty()
                    && !["NR", "G", "PG", "PG-13", "R", "NC-17"]
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(certification))
                {
                    out.push(("certification".into(), "Not a valid certification".into()));
                }
                for key in ["includeGenreIds", "excludeGenreIds", "includeCompanyIds", "excludeCompanyIds"] {
                    let value = text(s, key);
                    if !value.is_empty() && !ids_list(value) {
                        out.push((
                            key.to_string(),
                            "Ids must be comma (,) or pipe (|) separated numbers".into(),
                        ));
                    }
                }
            }
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let fetched = match self.0 {
            Variant::List => {
                Self::pages(cx, &format!("4/list/{}", text(s, "listId")), &[], None, None, true, true).await?
            }
            Variant::User => {
                let route = match text(s, "listType") {
                    "recommendations" => "recommendations",
                    "rated" => "rated",
                    "favorite" => "favorites",
                    _ => "watchlist",
                };
                let path = format!("4/account/{}/movie/{route}", text(s, "accountId"));
                Self::pages(cx, &path, &[], Some(text(s, "accessToken")), None, false, false).await?
            }
            Variant::Person => {
                let credits = Self::get(
                    cx,
                    &format!("3/person/{}/movie_credits", text(s, "personId")),
                    &[],
                    None,
                    Mode::Refresh,
                )
                .await?;
                let mut items = Vec::new();
                let dated = |m: &Value| !string(&m["release_date"]).is_empty();
                let item = |m: &Value| {
                    ListItem::tmdb(
                        int(&m["id"]).unwrap_or(0),
                        &string(&m["title"]),
                        year_of(&string(&m["release_date"])),
                    )
                };
                if flag(s, "personCast") {
                    for m in credits["cast"].as_array().into_iter().flatten().filter(|m| dated(m)) {
                        items.extend(item(m));
                    }
                }
                let mut departments = Vec::new();
                for (key, department) in [
                    ("personCastDirector", "Directing"),
                    ("personCastProducer", "Production"),
                    ("personCastSound", "Sound"),
                    ("personCastWriting", "Writing"),
                ] {
                    if flag(s, key) {
                        departments.push(department);
                    }
                }
                if !departments.is_empty() {
                    for m in credits["crew"].as_array().into_iter().flatten().filter(|m| dated(m)) {
                        if departments.contains(&string(&m["department"]).as_str()) {
                            items.extend(item(m));
                        }
                    }
                }
                Fetched::of(items)
            }
            Variant::Company => {
                Self::pages(
                    cx,
                    "3/discover/movie",
                    &[("with_companies", text(s, "companyId"))],
                    None,
                    None,
                    false,
                    false,
                )
                .await?
            }
            Variant::Keyword => {
                Self::pages(
                    cx,
                    "3/discover/movie",
                    &[("with_keywords", text(s, "keywordId"))],
                    None,
                    None,
                    false,
                    false,
                )
                .await?
            }
            Variant::Popular => {
                let today = Utc::now().date_naive();
                let ago = today.checked_sub_months(Months::new(3)).unwrap_or(today).to_string();
                let ahead = today.checked_add_months(Months::new(3)).unwrap_or(today).to_string();
                let today = today.to_string();
                let mut query: Vec<(&str, &str)> = Vec::new();
                match text(s, "tmdbListType") {
                    "theaters" => {
                        query.push(("primary_release_date.gte", &ago));
                        query.push(("primary_release_date.lte", &today));
                    }
                    "top" => query.push(("sort_by", "vote_average.desc")),
                    "upcoming" => {
                        query.push(("primary_release_date.gte", &today));
                        query.push(("primary_release_date.lte", &ahead));
                    }
                    _ => query.push(("sort_by", "popularity.desc")),
                }
                if !text(s, "certification").is_empty() {
                    query.push(("certification", text(s, "certification")));
                    query.push(("certification_country", "US"));
                }
                for (key, name) in [
                    ("minVotes", "vote_count.gte"),
                    ("minVoteAverage", "vote_average.gte"),
                    ("includeGenreIds", "with_genres"),
                    ("excludeGenreIds", "without_genres"),
                    ("includeCompanyIds", "with_companies"),
                    ("excludeCompanyIds", "without_companies"),
                    ("languageCode", "with_original_language"),
                ] {
                    if !text(s, key).is_empty() {
                        query.push((name, text(s, key)));
                    }
                }
                // Upstream reads the first three pages.
                Self::pages(cx, "3/discover/movie", &query, None, Some(3), false, false).await?
            }
        };
        Ok(fetched)
    }

    async fn action(
        &self,
        cx: &Context,
        name: &str,
        _settings: &Value,
        query: &Value,
    ) -> Result<ActionOutcome> {
        if self.0 != Variant::User {
            return Err(Error::invalid(format!("this kind of list has no action named {name}")));
        }
        let gateway = cx.gateway()?;
        match name {
            "startAuth" => {
                let answer = gateway
                    .provider_post_json(PROVIDER, &format!("{API}/4/auth/request_token"), &json!({}))
                    .await?;
                let token = string(&answer["request_token"]);
                if token.is_empty() {
                    return Err(Error::fetch("TMDb gave no request token"));
                }
                Ok(ActionOutcome::data(json!({
                    "url": format!("{INFO}/auth/access?request_token={token}"),
                    "requestToken": token,
                    "instructions": "Open the address, approve the request on TMDb, then come back."
                })))
            }
            "finishAuth" => {
                let token = string(&query["requestToken"]);
                if token.is_empty() {
                    return Err(Error::invalid("requestToken is required"));
                }
                match gateway
                    .provider_post_json(
                        PROVIDER,
                        &format!("{API}/4/auth/access_token"),
                        &json!({ "request_token": token }),
                    )
                    .await
                {
                    Ok(answer) => {
                        let (account, access) =
                            (string(&answer["account_id"]), string(&answer["access_token"]));
                        if account.is_empty() || access.is_empty() {
                            return Ok(ActionOutcome::pending(
                                json!({ "message": "TMDb has not approved the request yet" }),
                            ));
                        }
                        let mut settings = serde_json::Map::new();
                        settings.insert("accountId".into(), account.into());
                        settings.insert("accessToken".into(), access.into());
                        Ok(ActionOutcome::signed_in(settings))
                    }
                    // Until the request is approved TMDb refuses to exchange it.
                    Err(mediarr_metadata::Error::Unexpected { .. }) => {
                        Ok(ActionOutcome::pending(json!({ "message": "waiting for the approval on TMDb" })))
                    }
                    Err(other) => Err(other.into()),
                }
            }
            other => Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        }
    }
}
