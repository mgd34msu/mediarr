//! The copy of TVmaze.
//!
//! TVmaze lists every show it has, 250 to a page, and says which shows changed in the last
//! day, week or month. The copy is
//!
//! 1. an index of every show from that list, each as TVmaze gives it, which answers search,
//!    lookups by the identifiers of other sites, and the plain question for a show;
//! 2. the full answers (the show with its seasons, cast, other names and pictures, and every
//!    episode) of the shows at least as followed as the settings say, asked exactly as
//!    Mediarr asks for them;
//! 3. brought up to date from TVmaze's list of changed shows.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use futures_util::StreamExt as _;
use serde_json::{Value, json};
use url::Url;

use mediarr_db::copy::{Item, Store};
use super::{Run, body_of};
use crate::error::{Error, Result};
use crate::fetch::{Ask, Mode, Session};
use crate::gateway::Gateway;
use crate::providers::tvmaze::{API, episodes_ask, show_ask};

const SHOW: &str = "show";
const AT_ONCE: usize = 4;

/// What the index keeps of a show, as TVmaze lists it.
fn item_of(show: &Value, complete: bool) -> Option<Item> {
    let id = show["id"].as_i64()?.to_string();
    let name = show["name"].as_str().filter(|n| !n.is_empty())?.to_string();
    let mut plain = show.clone();
    if let Some(object) = plain.as_object_mut() {
        object.remove("_embedded");
    }
    let mut names = Vec::new();
    if let Some(akas) = show["_embedded"]["akas"].as_array() {
        names.extend(akas.iter().filter_map(|a| a["name"].as_str().map(str::to_string)));
    }
    let externals = &show["externals"];
    let mut external: Vec<(&'static str, String)> = Vec::new();
    for scheme in ["thetvdb", "tvrage"] {
        if let Some(value) = externals[scheme].as_i64().filter(|v| *v > 0) {
            external.push((if scheme == "thetvdb" { "thetvdb" } else { "tvrage" }, value.to_string()));
        }
    }
    if let Some(imdb) = externals["imdb"].as_str().filter(|v| !v.is_empty()) {
        external.push(("imdb", imdb.to_string()));
    }
    Some(Item {
        kind: SHOW,
        id,
        name,
        year: show["premiered"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        popularity: show["weight"].as_f64().unwrap_or(0.0),
        summary: plain,
        names,
        external,
        complete,
    })
}

/// The show a question for its plain answer is about.
fn plain_of(key: &str) -> Option<String> {
    let rest = key.strip_prefix(API)?.strip_prefix("/shows/")?;
    (rest.parse::<u64>().is_ok()).then(|| rest.to_string())
}

pub(super) async fn answer(
    store: &Store,
    key: &str,
    ready: bool,
    only: bool,
) -> Result<Option<(String, DateTime<Utc>)>> {
    if let Some(found) = store.doc(key).await? {
        return Ok(Some(found));
    }
    let now = Utc::now();
    if let Some(id) = plain_of(key) {
        return Ok(store.item(SHOW, &id).await?.map(|(summary, _)| (body_of(&summary), now)));
    }
    if !ready {
        return Ok(None);
    }
    let Ok(url) = Url::parse(key) else { return Ok(None) };
    let rest = key.strip_prefix(API).unwrap_or_default();
    if rest.starts_with("/lookup/shows?") {
        let Some((scheme, value)) = url.query_pairs().next() else { return Ok(None) };
        let found = store.by_external(SHOW, &scheme, &value).await?;
        return Ok(found.into_iter().next().map(|(_, summary)| (body_of(&summary), now)));
    }
    if rest.starts_with("/search/shows?") {
        let Some((_, words)) = url.query_pairs().find(|(k, _)| k == "q") else { return Ok(None) };
        let found = store.search(SHOW, &words, None, 10).await?;
        if found.is_empty() && !only {
            return Ok(None);
        }
        let top = found.first().map(|f| f.score).unwrap_or(1.0).max(1.0);
        let results: Vec<Value> =
            found.into_iter().map(|f| json!({ "score": f.score / top * 0.9, "show": f.summary })).collect();
        return Ok(Some((body_of(&Value::Array(results)), now)));
    }
    Ok(None)
}

pub(super) async fn keep(store: &Store, key: &str, body: &str) -> Result<()> {
    let Some(rest) = key.strip_prefix(API).and_then(|r| r.strip_prefix("/shows/")) else { return Ok(()) };
    let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if id.is_empty() {
        return Ok(());
    }
    if key == show_ask(&id)?.key() {
        store.put_doc(key, body).await?;
        if let Some(item) = serde_json::from_str::<Value>(body).ok().and_then(|s| item_of(&s, true)) {
            store.put_item(&item).await?;
        }
    } else if key == episodes_ask(&id)?.key() {
        store.put_doc(key, body).await?;
    }
    Ok(())
}

fn not_json(e: serde_json::Error) -> Error {
    Error::Unexpected { provider: "TVmaze".into(), detail: format!("the answer is not JSON: {e}") }
}

/// Reads one show whole: the show with what is embedded in it, and its episodes.
async fn read_show(session: &Session, store: &Store, id: &str) -> Result<()> {
    let show = show_ask(id)?;
    let body = match session.fetch_raw(&show, false).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(Error::NotFound(_)) => {
            store.remove_item(SHOW, id).await?;
            store.remove_docs_under(&format!("{API}/shows/{id}?")).await?;
            store.remove_docs_under(&format!("{API}/shows/{id}/")).await?;
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let episodes = episodes_ask(id)?;
    let listed = session.fetch_raw(&episodes, false).await?;
    store.put_doc(&episodes.key(), &String::from_utf8_lossy(&listed)).await?;
    store.put_doc(&show.key(), &body).await?;
    let value: Value = serde_json::from_str(&body).map_err(not_json)?;
    if let Some(item) = item_of(&value, true) {
        store.put_item(&item).await?;
    }
    Ok(())
}

/// Reads the list of every show into the index, from the page an interrupted read reached.
async fn index(session: &Session, store: &Store, run: &Run<'_>) -> Result<Option<u64>> {
    let mut page: u64 = store.state("index_page").await?.and_then(|p| p.parse().ok()).unwrap_or(0);
    let mut listed = 0;
    loop {
        if run.stopped() {
            return Ok(None);
        }
        run.report("reading TVmaze's list of shows", page, 0);
        let ask = Ask::get(API, &["shows"])?.query("page", &page.to_string());
        let shows: Value = match session.fetch_raw(&ask, false).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(not_json)?,
            // The page after the last one is not there.
            Err(Error::NotFound(_)) => break,
            Err(error) => return Err(error),
        };
        let Some(shows) = shows.as_array() else { break };
        if shows.is_empty() {
            break;
        }
        for show in shows {
            let Some(mut item) = item_of(show, false) else { continue };
            // A show read whole keeps its other names; the list does not have them.
            if let Some((_, true)) = store.item(SHOW, &item.id).await? {
                item.complete = true;
                if let Some((body, _)) = store.doc(&show_ask(&item.id)?.key()).await?
                    && let Some(whole) = serde_json::from_str::<Value>(&body).ok().and_then(|s| item_of(&s, true))
                {
                    item.names = whole.names;
                }
            }
            store.put_item(&item).await?;
            listed += 1;
        }
        page += 1;
        store.set_state("index_page", &page.to_string()).await?;
    }
    store.clear_state("index_page").await?;
    Ok(Some(listed))
}

/// Reads again the shows TVmaze says changed since the last update.
async fn changes(session: &Session, store: &Store, run: &Run<'_>) -> Result<Option<u64>> {
    let Some(since) = store.state("changes_since").await?.and_then(|s| s.parse::<i64>().ok()) else {
        return Ok(Some(0));
    };
    let age = Utc::now().timestamp() - since;
    let span = match age {
        a if a <= 86_400 => "day",
        a if a <= 7 * 86_400 => "week",
        a if a <= 30 * 86_400 => "month",
        // Too long ago: the list is read again whole.
        _ => return Ok(Some(0)),
    };
    let ask = Ask::get(API, &["updates", "shows"])?.query("since", span);
    let listed: Value = serde_json::from_slice(&session.fetch_raw(&ask, false).await?).map_err(not_json)?;
    let changed: Vec<String> = listed
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, at)| at.as_i64().is_some_and(|at| at >= since))
        .map(|(id, _)| id.clone())
        .collect();
    let total = changed.len() as u64;
    let mut done = 0;
    let mut reads = futures_util::stream::iter(changed.into_iter().map(|id| async move {
        let outcome = async {
            if store.is_complete(SHOW, &id).await? {
                return read_show(session, store, &id).await;
            }
            let plain = Ask::get(API, &["shows", &id])?;
            match session.fetch_raw(&plain, false).await {
                Ok(bytes) => {
                    let show: Value = serde_json::from_slice(&bytes).map_err(not_json)?;
                    if let Some(item) = item_of(&show, false) {
                        store.put_item(&item).await?;
                    }
                    Ok(())
                }
                Err(Error::NotFound(_)) => Ok(store.remove_item(SHOW, &id).await?),
                Err(error) => Err(error),
            }
        }
        .await;
        (outcome, id)
    }))
    .buffer_unordered(AT_ONCE);
    while let Some((outcome, id)) = reads.next().await {
        done += 1;
        run.report("reading changed shows", done, total);
        if let Err(error) = outcome {
            if matches!(error, Error::Unreachable { .. }) {
                return Err(error);
            }
            tracing::debug!(id, %error, "a changed TVmaze show could not be read again");
        }
        if run.stopped() {
            return Ok(None);
        }
    }
    Ok(Some(total))
}

/// Reads whole the shows at least as followed as the settings say that are not whole yet.
async fn fill(session: &Session, store: &Store, run: &Run<'_>, least: f64) -> Result<Option<u64>> {
    let total = store.count_pending(SHOW, least).await?;
    let mut done = 0;
    let mut failed: HashSet<String> = HashSet::new();
    loop {
        let batch: Vec<String> = store
            .pending(SHOW, least, 200 + failed.len() as u64)
            .await?
            .into_iter()
            .filter(|id| !failed.contains(id))
            .collect();
        if batch.is_empty() {
            return Ok(Some(done));
        }
        let mut reads = futures_util::stream::iter(
            batch.into_iter().map(|id| async move { (read_show(session, store, &id).await, id) }),
        )
        .buffer_unordered(AT_ONCE);
        while let Some((outcome, id)) = reads.next().await {
            done += 1;
            run.report("reading shows", done, total.max(done));
            if let Err(error) = outcome {
                if matches!(error, Error::Unreachable { .. }) {
                    return Err(error);
                }
                tracing::debug!(id, %error, "a TVmaze show could not be read for the copy");
                failed.insert(id);
            }
            if run.stopped() {
                return Ok(None);
            }
        }
    }
}

pub(super) async fn sync(gateway: &Arc<Gateway>, store: &Store, run: &Run<'_>) -> Result<Option<String>> {
    let settings = run.copies.settings().tvmaze;
    let runtime = gateway.runtime("tvmaze")?;
    let session = gateway.session(runtime, Mode::Normal);
    let started = Utc::now().timestamp();
    let mut said = Vec::new();
    let since = store.state("changes_since").await?.and_then(|s| s.parse::<i64>().ok());
    let whole_list = since.is_none_or(|at| started - at > 30 * 86_400) || store.state("index_page").await?.is_some();
    if whole_list {
        match index(&session, store, run).await? {
            Some(n) => said.push(format!("{n} shows listed")),
            None => return Ok(None),
        }
    } else {
        match changes(&session, store, run).await? {
            Some(0) => {}
            Some(n) => said.push(format!("{n} changed shows read again")),
            None => return Ok(None),
        }
    }
    store.set_state("changes_since", &started.to_string()).await?;
    match fill(&session, store, run, f64::from(settings.min_weight)).await? {
        Some(0) => {}
        Some(n) => said.push(format!("{n} shows read whole")),
        None => return Ok(None),
    }
    Ok(Some(if said.is_empty() { "nothing had changed".into() } else { said.join(", ") }))
}
