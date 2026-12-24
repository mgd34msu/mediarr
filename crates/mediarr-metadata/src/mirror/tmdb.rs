//! The copy of TMDB.
//!
//! TMDB publishes every day a list of the identifiers of all its movies and series, with how
//! popular each is, and keeps lists of what changed on each day. The copy is
//!
//! 1. an index of every title from those daily lists, which makes search and lookups work
//!    for any title, popular or not (adult titles have lists of their own);
//! 2. the full answers (details, seasons with their episodes) of every title, asked exactly
//!    as Mediarr asks for them, so that the copy answers the same questions word for word,
//!    the most popular first;
//! 3. brought up to date from TMDB's lists of changes, and from the next daily list for
//!    titles that are new.
//!
//! Search and finding a title by the identifier of another site are answered from the index
//! in TMDB's own shape. A title looked up before the fill reached it is read from TMDB and
//! kept from then on.

use std::collections::HashSet;
use std::io::{BufRead as _, BufReader};
use std::sync::Arc;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use url::Url;

use super::{Run, body_of, pump, today};
use crate::error::{Error, Result};
use crate::fetch::{Ask, Mode, Session};
use crate::gateway::Gateway;
use crate::providers::tmdb::{API, configuration_ask, movie_ask, season_ask, series_ask};
use mediarr_db::copy::{Batch, Found, Item, Store};

const MOVIE: &str = "movie";
const TV: &str = "tv";
/// Titles asked for at once, enough to keep to TMDB's rate limit, which holds them back as it
/// must.
const AT_ONCE: usize = 24;
/// The span of one question for TMDB's lists of changes: a day, so that every page of a
/// day can be read.
const CHANGES_SPAN_DAYS: i64 = 1;

fn year_of(date: Option<&str>) -> Option<i32> {
    date.and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).filter(|y| *y > 0)
}

fn texts<'a>(value: &'a Value, list: &str, field: &'a str) -> impl Iterator<Item = String> + 'a {
    value[list].as_array().into_iter().flatten().filter_map(move |v| v[field].as_str().map(str::to_string))
}

/// What the index keeps of a title, from its details.
fn item_of(kind: &'static str, details: &Value) -> Option<Item> {
    let id = details["id"].as_i64()?.to_string();
    let external = &details["external_ids"];
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let mut ids: Vec<(&'static str, String)> = Vec::new();
    if let Some(imdb) = text(&details["imdb_id"]).or_else(|| text(&external["imdb_id"])) {
        ids.push(("imdb", imdb));
    }
    if let Some(tvdb) = external["tvdb_id"].as_i64().filter(|v| *v > 0) {
        ids.push(("tvdb", tvdb.to_string()));
    }
    let mut names = Vec::new();
    let (name, summary, year);
    if kind == MOVIE {
        name = text(&details["title"]).or_else(|| text(&details["original_title"]))?;
        year = year_of(details["release_date"].as_str());
        names.extend(text(&details["original_title"]));
        names.extend(texts(&details["alternative_titles"], "titles", "title"));
        names.extend(
            details["translations"]["translations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| text(&t["data"]["title"])),
        );
        summary = json!({
            "id": details["id"], "title": details["title"], "original_title": details["original_title"],
            "release_date": details["release_date"], "overview": details["overview"], "status": details["status"],
            "popularity": details["popularity"], "poster_path": details["poster_path"],
            "backdrop_path": details["backdrop_path"], "imdb_id": details["imdb_id"],
            "wikidata_id": external["wikidata_id"], "vote_average": details["vote_average"],
            "vote_count": details["vote_count"], "adult": details["adult"],
        });
    } else {
        name = text(&details["name"]).or_else(|| text(&details["original_name"]))?;
        year = year_of(details["first_air_date"].as_str());
        names.extend(text(&details["original_name"]));
        names.extend(texts(&details["alternative_titles"], "results", "title"));
        names.extend(
            details["translations"]["translations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| text(&t["data"]["name"])),
        );
        summary = json!({
            "id": details["id"], "name": details["name"], "original_name": details["original_name"],
            "first_air_date": details["first_air_date"], "overview": details["overview"],
            "status": details["status"], "popularity": details["popularity"],
            "origin_country": details["origin_country"], "poster_path": details["poster_path"],
            "backdrop_path": details["backdrop_path"], "external_ids": external,
            "vote_average": details["vote_average"], "vote_count": details["vote_count"],
            "adult": details["adult"],
        });
    }
    Some(Item {
        kind,
        id,
        name,
        year,
        popularity: details["popularity"].as_f64().unwrap_or(0.0),
        summary,
        names,
        external: ids,
        complete: true,
    })
}

/// The kind and identifier of a question for a title's details, when it is one.
pub(super) fn details_of(key: &str) -> Option<(&'static str, String)> {
    let url = Url::parse(key).ok()?;
    let rest = url.path().strip_prefix("/3/")?;
    let mut parts = rest.split('/');
    let kind = match parts.next()? {
        "movie" => MOVIE,
        "tv" => TV,
        _ => return None,
    };
    let id = parts.next()?.to_string();
    if parts.next().is_some() || id.parse::<u64>().is_err() {
        return None;
    }
    let asked = if kind == MOVIE { movie_ask(&id) } else { series_ask(&id) }.ok()?;
    (asked.key() == key).then_some((kind, id))
}

/// The series a question for one of its seasons is about, when it is one.
pub(super) fn season_of(key: &str) -> Option<(&'static str, String)> {
    let url = Url::parse(key).ok()?;
    let mut parts = url.path().strip_prefix("/3/tv/")?.split('/');
    let id = parts.next()?.to_string();
    if parts.next()? != "season" {
        return None;
    }
    let number = parts.next()?.parse().ok()?;
    (season_ask(&id, number).ok()?.key() == key).then_some((TV, id))
}

/// Whether a copy can hold an answer to the question at all: a title's details, seasons and
/// identifiers elsewhere, and what the index answers. Lists, collections, people and the
/// pages to browse are not copied.
pub(super) fn holds(key: &str) -> bool {
    let Some(rest) = key.strip_prefix(API) else { return false };
    let path = rest.split('?').next().unwrap_or("").trim_start_matches('/');
    matches!(
        path.split('/').collect::<Vec<_>>().as_slice(),
        ["configuration"]
            | ["find", _]
            | ["search", "movie" | "tv"]
            | ["movie" | "tv", _, "external_ids"]
            | ["tv", _, "season", _]
    ) || details_of(key).is_some()
}

fn query_of(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

/// What the copy answers to a question kept under `key`: an answer as TMDB gave it, or one
/// made from the index in TMDB's shape. `index` is when the index was last brought up to date,
/// once it is whole, so that what it does not list is not at TMDB either.
pub(super) async fn answer(
    store: &Store,
    key: &str,
    index: Option<DateTime<Utc>>,
    only: bool,
    hide_adult: bool,
) -> Result<Option<(String, DateTime<Utc>)>> {
    if let Some(found) = store.doc(key).await? {
        return Ok(Some(found));
    }
    let Some(rest) = key.strip_prefix(API) else { return Ok(None) };
    let Ok(url) = Url::parse(key) else { return Ok(None) };
    let segments: Vec<&str> =
        rest.split('?').next().unwrap_or("").trim_start_matches('/').split('/').collect();
    match segments.as_slice() {
        // The identifiers of a title at other sites, from its details.
        [kind @ ("movie" | "tv"), id, "external_ids"] => {
            let details = if *kind == "movie" { movie_ask(id)? } else { series_ask(id)? };
            let Some((body, at)) = store.doc(&details.key()).await? else { return Ok(None) };
            let Ok(details) = serde_json::from_str::<Value>(&body) else { return Ok(None) };
            let mut ids = details["external_ids"].clone();
            if !ids.is_object() {
                return Ok(None);
            }
            ids["id"] = details["id"].clone();
            Ok(Some((body_of(&ids), at)))
        }
        ["find", value] => {
            let Some(index) = index else { return Ok(None) };
            let scheme = match query_of(&url, "external_source").as_deref() {
                Some("imdb_id") => "imdb",
                Some("tvdb_id") => "tvdb",
                _ => return Ok(None),
            };
            let movies: Vec<Value> =
                store.by_external(MOVIE, scheme, value).await?.into_iter().map(|f| f.1).collect();
            let series: Vec<Value> =
                store.by_external(TV, scheme, value).await?.into_iter().map(|f| f.1).collect();
            // Only titles read whole carry these identifiers: that none does is no answer.
            if movies.is_empty() && series.is_empty() && !only {
                return Ok(None);
            }
            Ok(Some((
                body_of(&json!({ "movie_results": movies, "tv_results": series, "person_results": [],
                    "tv_episode_results": [], "tv_season_results": [] })),
                index,
            )))
        }
        ["search", kind @ ("movie" | "tv")] => {
            let (Some(index), Some(words)) = (index, query_of(&url, "query")) else { return Ok(None) };
            // The index makes one page, in English. Others are TMDB's to make.
            let page: u32 = query_of(&url, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
            let english = query_of(&url, "language").is_none_or(|l| l.starts_with("en"));
            if (page > 1 || !english) && !only {
                return Ok(None);
            }
            let year = query_of(&url, if *kind == "movie" { "year" } else { "first_air_date_year" })
                .and_then(|y| y.parse().ok());
            let kind = if *kind == "movie" { MOVIE } else { TV };
            let mut found = Vec::new();
            for title in store.search(kind, &words, year, 40).await? {
                if page == 1 && found.len() < 20 && !(hide_adult && is_adult(store, kind, &title).await?) {
                    found.push(title);
                }
            }
            // Nothing found here is asked of TMDB, unless the copy is all there is.
            if found.is_empty() && !only {
                return Ok(None);
            }
            let results: Vec<Value> = found.into_iter().map(|f| f.summary).collect();
            let total = results.len();
            Ok(Some((
                body_of(
                    &json!({ "page": page, "results": results, "total_pages": 1, "total_results": total }),
                ),
                index,
            )))
        }
        _ => Ok(None),
    }
}

/// Whether TMDB marks a title a search found as adult. The summary of a series read whole may
/// lack the mark; the answer it was made from has it.
async fn is_adult(store: &Store, kind: &str, title: &Found) -> Result<bool> {
    if let Some(adult) = title.summary["adult"].as_bool() {
        return Ok(adult);
    }
    let ask = if kind == MOVIE { movie_ask(&title.id)? } else { series_ask(&title.id)? };
    let Some((body, _)) = store.doc(&ask.key()).await? else { return Ok(false) };
    Ok(serde_json::from_str::<Value>(&body).is_ok_and(|details| details["adult"].as_bool() == Some(true)))
}

/// Keeps what TMDB answered: a title's details, its seasons, TMDB's configuration.
pub(super) async fn keep(store: &Store, key: &str, body: &str) -> Result<()> {
    if let Some((kind, _)) = details_of(key) {
        watch_changes(store, kind).await?;
        store.put_doc(key, body).await?;
        if let Some(mut item) = serde_json::from_str::<Value>(body).ok().and_then(|d| item_of(kind, &d)) {
            // The details are all there is of a movie. A series is whole with its seasons,
            // which the update reads; one that is whole already stays so.
            item.complete = kind == MOVIE;
            store.put_item(&item).await?;
        }
        return Ok(());
    }
    let Some(rest) = key.strip_prefix(API) else { return Ok(()) };
    let path = rest.split('?').next().unwrap_or("");
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let kept = matches!(segments.as_slice(), ["configuration"] | ["tv", _, "season", _]);
    if kept {
        store.put_doc(key, body).await?;
    }
    Ok(())
}

/// What the state of a daily list read today says: the day, and that every title of it was
/// kept (copies made before adult titles were kept read their list again).
fn listed_today() -> String {
    format!("{} all", today())
}

/// Takes a title out of the copy, with every answer about it.
async fn forget(store: &Store, kind: &str, id: &str) -> Result<()> {
    store.remove_item(kind, id).await?;
    store.remove_docs_under(&format!("{API}/{kind}/{id}?")).await?;
    Ok(store.remove_docs_under(&format!("{API}/{kind}/{id}/")).await?)
}

/// Reads one title whole: its details and, for a series, every season. It is gone when TMDB
/// does not have it any more.
async fn read_title(session: &Session, kind: &'static str, id: &str) -> Result<Batch> {
    let ask = if kind == MOVIE { movie_ask(id)? } else { series_ask(id)? };
    let body = match session.fetch_raw(&ask, true).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(Error::NotFound(_)) => {
            return Ok(Batch {
                gone: vec![(
                    kind,
                    id.to_string(),
                    vec![format!("{API}/{kind}/{id}?"), format!("{API}/{kind}/{id}/")],
                )],
                ..Batch::default()
            });
        }
        Err(error) => return Err(error),
    };
    // Reading a large answer is work for a processor of its own.
    let (body, details, item) = tokio::task::spawn_blocking(move || {
        let details: std::result::Result<Value, _> = serde_json::from_str(&body);
        let item = details.as_ref().ok().and_then(|d| item_of(kind, d));
        (body, details, item)
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?;
    let details = details.map_err(|e| Error::Unexpected {
        provider: "TMDB".into(),
        detail: format!("the answer is not JSON: {e}"),
    })?;
    // Without an entry in the index the title would count as not read, and be asked for again
    // without end.
    let Some(item) = item.filter(|item| item.id == id) else {
        return Err(Error::Unexpected {
            provider: "TMDB".into(),
            detail: format!("its answer for {kind} {id} holds no title"),
        });
    };
    let mut batch = Batch::default();
    if kind == TV {
        let numbers: Vec<i64> = details["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["season_number"].as_i64())
            .collect();
        for number in numbers {
            let season = season_ask(id, number)?;
            match session.fetch_raw(&season, true).await {
                Ok(bytes) => batch.docs.push((season.key(), String::from_utf8_lossy(&bytes).into_owned())),
                Err(Error::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    batch.docs.push((ask.key(), body));
    batch.items.push(item);
    Ok(batch)
}

/// TMDB lists adult titles apart from the others.
fn export_name(kind: &str, adult: bool, day: NaiveDate) -> String {
    let apart = if adult { "adult_" } else { "" };
    let list = if kind == MOVIE { "movie_ids" } else { "tv_series_ids" };
    format!("https://files.tmdb.org/p/exports/{apart}{list}_{}.json.gz", day.format("%m_%d_%Y"))
}

/// The newest daily list of a kind: today's when it is out, else yesterday's.
async fn export(session: &Session, kind: &str, adult: bool) -> Result<(NaiveDate, Vec<u8>)> {
    let mut last = None;
    for back in 0..3 {
        let day = today() - Duration::days(back);
        let ask = Ask::at(&export_name(kind, adult, day))?.accept("*/*");
        match session.fetch_raw(&ask, false).await {
            Ok(bytes) => return Ok((day, bytes)),
            Err(Error::NotFound(what)) => last = Some(what),
            // Not published yet answers 403 at TMDB's file host.
            Err(Error::Unexpected { detail, .. }) if detail.contains("403") => last = Some(detail),
            Err(error) => return Err(error),
        }
    }
    Err(Error::NotFound(format!(
        "TMDB's daily list of {}{kind} identifiers ({})",
        if adult { "adult " } else { "" },
        last.unwrap_or_default()
    )))
}

/// What the daily lists hold: every title, as `(id, name, popularity, adult)`, and every
/// identifier listed.
type Listed = (Vec<(String, String, f64, bool)>, HashSet<String>);

/// Reads the daily lists of a kind into the index; titles no longer listed are taken out.
async fn index(session: &Session, store: &Store, run: &Run<'_>, kind: &'static str) -> Result<String> {
    run.report(
        if kind == MOVIE { "reading TMDB's list of movies" } else { "reading TMDB's list of series" },
        0,
        0,
    );
    let (day, gz) = export(session, kind, false).await?;
    let adult = match export(session, kind, true).await {
        Ok((_, gz)) => Some(gz),
        Err(Error::NotFound(what)) => {
            tracing::warn!("{what} could not be found; no title is taken out of the copy without it");
            None
        }
        Err(error) => return Err(error),
    };
    let all_listed = adult.is_some();
    let entries = tokio::task::spawn_blocking(move || -> Result<Listed> {
        let mut kept = Vec::new();
        let mut listed = HashSet::new();
        for (gz, adult) in [Some((gz, false)), adult.map(|gz| (gz, true))].into_iter().flatten() {
            for line in BufReader::new(GzDecoder::new(gz.as_slice())).lines() {
                let line =
                    line.map_err(|e| Error::Unexpected { provider: "TMDB".into(), detail: e.to_string() })?;
                let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(id) = entry["id"].as_i64() else { continue };
                listed.insert(id.to_string());
                let name =
                    entry["original_title"].as_str().or(entry["original_name"].as_str()).unwrap_or_default();
                kept.push((
                    id.to_string(),
                    name.to_string(),
                    entry["popularity"].as_f64().unwrap_or(0.0),
                    entry["adult"].as_bool().unwrap_or(adult),
                ));
            }
        }
        Ok((kept, listed))
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))??;
    let (entries, listed) = entries;
    run.report("indexing", 0, entries.len() as u64);
    let added = store.put_index(kind, &entries).await?;
    let mut gone = 0;
    let known = if all_listed { store.ids(kind).await? } else { Vec::new() };
    for (id, _) in known {
        if !listed.contains(&id) {
            forget(store, kind, &id).await?;
            gone += 1;
        }
    }
    // The day it was read on, not the day of the list: yesterday's list is the newest one
    // until TMDB publishes today's.
    store.set_state(&format!("export_{kind}"), &listed_today()).await?;
    Ok(format!("{} {kind} titles listed ({day}), {added} new, {gone} gone", entries.len()))
}

/// Notes the day from which TMDB's changes of a kind are to be read, unless one is noted. It
/// is done before the first title of the kind is kept: what TMDB changes from then on is not
/// in the copy, however long the first fill takes.
async fn watch_changes(store: &Store, kind: &str) -> Result<()> {
    let key = format!("changes_{kind}");
    if store.state(&key).await?.is_none() {
        store.set_state(&key, &today().to_string()).await?;
    }
    Ok(())
}

/// Reads again the titles TMDB says changed since the copy was last brought up to date.
async fn changes(session: &Session, store: &Store, run: &Run<'_>, kind: &'static str) -> Result<Option<u64>> {
    let since = store.state(&format!("changes_{kind}")).await?;
    let Some(mut from) = since.and_then(|day| day.parse::<NaiveDate>().ok()) else { return Ok(Some(0)) };
    let mut read = 0;
    let end = today();
    while from <= end {
        let to = (from + Duration::days(CHANGES_SPAN_DAYS - 1)).min(end);
        let mut changed = Vec::new();
        let mut page = 1;
        loop {
            let ask = Ask::get(API, &[kind, "changes"])?
                .query("start_date", &from.to_string())
                .query("end_date", &to.to_string())
                .query("page", &page.to_string());
            let listed: Value =
                serde_json::from_slice(&session.fetch_raw(&ask, true).await?).map_err(|e| {
                    Error::Unexpected {
                        provider: "TMDB".into(),
                        detail: format!("the list of changes is not JSON: {e}"),
                    }
                })?;
            changed.extend(
                listed["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["id"].as_i64())
                    .map(|i| i.to_string()),
            );
            let pages = listed["total_pages"].as_i64().unwrap_or(1);
            if page >= pages {
                break;
            }
            page += 1;
        }
        let mut known = Vec::new();
        for id in changed {
            if store.is_complete(kind, &id).await? {
                known.push(id);
            }
        }
        let total = known.len() as u64;
        let phase = format!("reading changed {kind} titles from {from}");
        let pumped = pump(store, run, &phase, 0, total, known, AT_ONCE, |id| async move {
            (read_title(session, kind, &id).await, id)
        })
        .await?;
        let Some(pumped) = pumped else { return Ok(None) };
        // What could not be read is marked to be read whole again: the day of its change is
        // not asked for again.
        for id in &pumped.failed {
            store.mark_incomplete(kind, id).await?;
        }
        read += total - pumped.failed.len() as u64;
        store.set_state(&format!("changes_{kind}"), &to.to_string()).await?;
        from = to + Duration::days(1);
    }
    Ok(Some(read))
}

/// Reads whole every title that is not whole yet, the most popular first. Answers how many
/// were read and how many could not be.
async fn fill(
    session: &Session,
    store: &Store,
    run: &Run<'_>,
    kind: &'static str,
) -> Result<Option<(u64, usize)>> {
    let least = f64::MIN;
    let total = store.count_pending(kind, least).await?;
    let mut done = 0;
    let mut failed: HashSet<String> = HashSet::new();
    loop {
        let batch: Vec<String> = store
            .pending(kind, least, 2000 + failed.len() as u64)
            .await?
            .into_iter()
            .filter(|id| !failed.contains(id))
            .collect();
        if batch.is_empty() {
            return Ok(Some((done - failed.len() as u64, failed.len())));
        }
        let phase = if kind == MOVIE { "reading movies" } else { "reading series" };
        let pumped = pump(store, run, phase, done, total, batch, AT_ONCE, |id| async move {
            (read_title(session, kind, &id).await, id)
        })
        .await?;
        let Some(pumped) = pumped else { return Ok(None) };
        done += pumped.done;
        failed.extend(pumped.failed);
    }
}

pub(super) async fn sync(gateway: &Arc<Gateway>, store: &Store, run: &Run<'_>) -> Result<Option<String>> {
    let runtime = gateway.runtime("tmdb")?;
    let session = gateway.session(runtime, Mode::Normal);
    for kind in [MOVIE, TV] {
        watch_changes(store, kind).await?;
    }
    run.report("reading TMDB's configuration", 0, 0);
    let configuration = configuration_ask()?;
    let body = session.fetch_raw(&configuration, true).await?;
    store.put_doc(&configuration.key(), &String::from_utf8_lossy(&body)).await?;
    let mut said = Vec::new();
    let began = today();
    for kind in [MOVIE, TV] {
        if run.stopped() {
            return Ok(None);
        }
        let listed_on = store.state(&format!("export_{kind}")).await?;
        // The daily list is read once a day, not again when a fill goes on.
        if listed_on.as_deref() != Some(listed_today().as_str()) {
            said.push(index(&session, store, run, kind).await?);
        }
        match changes(&session, store, run, kind).await? {
            Some(0) => {}
            Some(n) => said.push(format!("{n} changed {kind} titles read again")),
            None => return Ok(None),
        }
        let Some((read, unread)) = fill(&session, store, run, kind).await? else { return Ok(None) };
        if read > 0 {
            said.push(format!("{read} {kind} titles read whole"));
        }
        if unread > 0 {
            said.push(format!("{unread} {kind} titles could not be read and are tried again next time"));
        }
    }
    // A fill that took days is followed at once by what changed while it ran.
    if today() > began {
        for kind in [MOVIE, TV] {
            match changes(&session, store, run, kind).await? {
                Some(0) => {}
                Some(n) => said.push(format!("{n} {kind} titles changed meanwhile and were read again")),
                None => return Ok(None),
            }
        }
    }
    Ok(Some(if said.is_empty() { "nothing had changed".into() } else { said.join(", ") }))
}
