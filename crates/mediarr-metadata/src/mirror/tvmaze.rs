//! The copy of TVmaze.
//!
//! TVmaze lists every show it has, 250 to a page, and says which shows changed in the last
//! day, week or month. The copy is
//!
//! 1. an index of every show from that list, each as TVmaze gives it, which answers search,
//!    lookups by the identifiers of other sites, and the plain question for a show;
//! 2. the full answers (the show with its seasons, cast, other names and pictures, and every
//!    episode) of every show, asked exactly as Mediarr asks for them, the most followed first;
//! 3. brought up to date from TVmaze's list of changed shows. The list of every show is
//!    read again now and then for the shows that are gone; its pages can be a day old, so
//!    that it does not stand in for the list of changes.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use url::Url;

use super::{Run, body_of, pump};
use crate::error::{Error, Result};
use crate::fetch::{Ask, Mode, Session};
use crate::gateway::Gateway;
use crate::providers::tvmaze::{API, episodes_ask, show_ask};
use mediarr_db::copy::{Batch, Item, Store};

const SHOW: &str = "show";
const AT_ONCE: usize = 8;
/// The state that keeps, with commas between them, the changed shows that could not be read and
/// are not in the index, so that nothing else would ask for them again.
const UNLISTED: &str = "unlisted";
/// The list of every show is read again this often, which is how a show TVmaze removed is
/// noticed.
const LIST_AGAIN: i64 = 30 * 86_400;
/// The state that says when the read of the list began that `index_page` belongs to.
const LIST_BEGAN: &str = "list_began";
/// TVmaze tells what changed in this time. After longer without an update, the list of every
/// show says what changed.
const CHANGES_REACH: i64 = 30 * 86_400;
/// TVmaze's answers can be this old when they are given.
const ANSWER_AGE: i64 = 3600;
/// The pages of the list of every show can be this old when they are given.
const LIST_AGE: i64 = 86_400;
/// More shows missing from the list than this is not shows having been removed.
const MOST_REMOVED: usize = 2000;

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

/// The show a question for its full answer or for its episodes is about.
pub(super) fn show_of(key: &str) -> Option<(&'static str, String)> {
    let rest = key.strip_prefix(API)?.strip_prefix("/shows/")?;
    let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let asked = [show_ask(&id), episodes_ask(&id)];
    asked.into_iter().flatten().any(|ask| ask.key() == key).then_some((SHOW, id))
}

/// What the copy answers to a question kept under `key`. `index` is when the index was last
/// brought up to date, once it is whole.
pub(super) async fn answer(
    store: &Store,
    key: &str,
    index: Option<DateTime<Utc>>,
    only: bool,
) -> Result<Option<(String, DateTime<Utc>)>> {
    if let Some(found) = store.doc(key).await? {
        return Ok(Some(found));
    }
    let Some(index) = index else { return Ok(None) };
    if let Some(id) = plain_of(key) {
        return Ok(store.item(SHOW, &id).await?.map(|(summary, _)| (body_of(&summary), index)));
    }
    let Ok(url) = Url::parse(key) else { return Ok(None) };
    let rest = key.strip_prefix(API).unwrap_or_default();
    if rest.starts_with("/lookup/shows?") {
        let Some((scheme, value)) = url.query_pairs().next() else { return Ok(None) };
        let found = store.by_external(SHOW, &scheme, &value).await?;
        return Ok(found.into_iter().next().map(|(_, summary)| (body_of(&summary), index)));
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
        return Ok(Some((body_of(&Value::Array(results)), index)));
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
        // Its episodes are not in the copy with it; the update reads both.
        if let Some(item) = serde_json::from_str::<Value>(body).ok().and_then(|s| item_of(&s, false)) {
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
async fn read_show(session: &Session, id: &str) -> Result<Batch> {
    let show = show_ask(id)?;
    let body = match session.fetch_raw(&show, false).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(Error::NotFound(_)) => return Ok(gone(id)),
        Err(error) => return Err(error),
    };
    let value: Value = serde_json::from_str(&body).map_err(not_json)?;
    // Without an entry in the index the show would count as not read, and be asked for again
    // without end.
    let Some(item) = item_of(&value, true).filter(|item| item.id == id) else {
        return Err(Error::Unexpected {
            provider: "TVmaze".into(),
            detail: format!("its answer for show {id} holds no show"),
        });
    };
    let episodes = episodes_ask(id)?;
    let listed = session.fetch_raw(&episodes, false).await?;
    Ok(Batch {
        items: vec![item],
        docs: vec![(episodes.key(), String::from_utf8_lossy(&listed).into_owned()), (show.key(), body)],
        gone: Vec::new(),
    })
}

/// A show TVmaze does not have any more, with every answer about it.
fn gone(id: &str) -> Batch {
    Batch {
        gone: vec![(SHOW, id.to_string(), vec![format!("{API}/shows/{id}?"), format!("{API}/shows/{id}/")])],
        ..Batch::default()
    }
}

/// Reads the list of every show into the index, from the page an interrupted read reached.
/// Answers how many shows it listed, and when the read began.
async fn index(session: &Session, store: &Store, run: &Run<'_>) -> Result<Option<(u64, i64)>> {
    let reached = store.state("index_page").await?.and_then(|p| p.parse().ok());
    let began = store.state(LIST_BEGAN).await?.and_then(|at| at.parse::<i64>().ok());
    let now = Utc::now().timestamp();
    let (mut page, began): (u64, i64) = match (reached, began) {
        // The shows on the pages read already that changed since then can still be asked for.
        (Some(page), Some(began)) if now - began <= CHANGES_REACH - LIST_AGE => (page, began),
        _ => {
            store.clear_state("index_page").await?;
            store.set_state(LIST_BEGAN, &now.to_string()).await?;
            (0, now)
        }
    };
    let mut listed = 0;
    // Only a read from the first page on tells what the list does not hold.
    let mut on_list = (page == 0).then(HashSet::new);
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
            if let Some(on_list) = &mut on_list {
                on_list.insert(item.id.clone());
            }
            let kept = store.item(SHOW, &item.id).await?;
            // The page is older than what was read of the show since.
            if kept.as_ref().is_some_and(|(kept, _)| kept["updated"].as_i64() > show["updated"].as_i64()) {
                continue;
            }
            // A show read whole keeps its other names; the list does not have them.
            if let Some((kept, true)) = kept {
                // Changed at TVmaze since it was read whole: it is read whole again.
                if show["updated"].as_i64() > kept["updated"].as_i64() {
                    match read_show(session, &item.id).await {
                        Ok(batch) => store.write(batch).await?,
                        Err(error) if super::fatal(&error) => return Err(error),
                        Err(error) => {
                            tracing::debug!(id = item.id, %error, "a changed TVmaze show could not be read again");
                            // It is read with the shows that are not whole yet.
                            store.mark_incomplete(SHOW, &item.id).await?;
                        }
                    }
                    continue;
                }
                item.complete = true;
                if let Some((body, _)) = store.doc(&show_ask(&item.id)?.key()).await?
                    && let Some(whole) =
                        serde_json::from_str::<Value>(&body).ok().and_then(|s| item_of(&s, true))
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
    if let Some(on_list) = on_list
        && !remove_unlisted(session, store, run, &on_list).await?
    {
        return Ok(None);
    }
    store.clear_state("index_page").await?;
    store.set_state("listed_at", &Utc::now().timestamp().to_string()).await?;
    Ok(Some((listed, began)))
}

/// Takes out the shows that are not on the list any more and that TVmaze says it does not
/// have. False when the run was stopped.
async fn remove_unlisted(
    session: &Session,
    store: &Store,
    run: &Run<'_>,
    on_list: &HashSet<String>,
) -> Result<bool> {
    let missing: Vec<String> =
        store.ids(SHOW).await?.into_iter().map(|(id, _)| id).filter(|id| !on_list.contains(id)).collect();
    if on_list.is_empty() || missing.len() > MOST_REMOVED {
        return Ok(true);
    }
    for (done, id) in missing.iter().enumerate() {
        if run.stopped() {
            return Ok(false);
        }
        run.report("looking for removed shows", done as u64, missing.len() as u64);
        let plain = Ask::get(API, &["shows", id])?;
        match session.fetch_raw(&plain, false).await {
            Err(Error::NotFound(_)) => store.write(gone(id)).await?,
            Err(error) if super::fatal(&error) => return Err(error),
            _ => {}
        }
    }
    Ok(true)
}

/// Reads again the shows TVmaze says changed since `since`, which is within its reach.
async fn changes(session: &Session, store: &Store, run: &Run<'_>, since: i64) -> Result<Option<u64>> {
    let span = match Utc::now().timestamp() - since {
        age if age <= 86_400 => "day",
        age if age <= 7 * 86_400 => "week",
        _ => "month",
    };
    let ask = Ask::get(API, &["updates", "shows"])?.query("since", span);
    let listed: Value = serde_json::from_slice(&session.fetch_raw(&ask, false).await?).map_err(not_json)?;
    let mut changed: HashSet<String> = listed
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, at)| at.as_i64().is_some_and(|at| at >= since))
        .map(|(id, _)| id.clone())
        .collect();
    let unlisted = store.state(UNLISTED).await?.unwrap_or_default();
    changed.extend(unlisted.split(',').filter(|id| !id.is_empty()).map(str::to_string));
    let total = changed.len() as u64;
    let changed = changed.into_iter().collect();
    let pumped = pump(store, run, "reading changed shows", 0, total, changed, AT_ONCE, |id| async move {
        let outcome = async {
            if store.is_complete(SHOW, &id).await? {
                return read_show(session, &id).await;
            }
            let plain = Ask::get(API, &["shows", &id])?;
            match session.fetch_raw(&plain, false).await {
                Ok(bytes) => {
                    let show: Value = serde_json::from_slice(&bytes).map_err(not_json)?;
                    Ok(Batch { items: item_of(&show, false).into_iter().collect(), ..Batch::default() })
                }
                Err(Error::NotFound(_)) => Ok(gone(&id)),
                Err(error) => Err(error),
            }
        }
        .await;
        (outcome, id)
    })
    .await?;
    let Some(pumped) = pumped else { return Ok(None) };
    // The list of changes is asked from now on: what could not be read has to be noted here.
    let mut unlisted = Vec::new();
    for id in &pumped.failed {
        if store.item(SHOW, id).await?.is_some() {
            store.mark_incomplete(SHOW, id).await?;
        } else {
            unlisted.push(id.as_str());
        }
    }
    store.set_state(UNLISTED, &unlisted.join(",")).await?;
    Ok(Some(total - pumped.failed.len() as u64))
}

/// Reads whole every show that is not whole yet, the most followed first. Answers how many
/// were read and how many could not be.
async fn fill(session: &Session, store: &Store, run: &Run<'_>) -> Result<Option<(u64, usize)>> {
    let least = f64::MIN;
    let total = store.count_pending(SHOW, least).await?;
    let mut done = 0;
    let mut failed: HashSet<String> = HashSet::new();
    loop {
        let batch: Vec<String> = store
            .pending(SHOW, least, 1000 + failed.len() as u64)
            .await?
            .into_iter()
            .filter(|id| !failed.contains(id))
            .collect();
        if batch.is_empty() {
            return Ok(Some((done - failed.len() as u64, failed.len())));
        }
        let pumped = pump(store, run, "reading shows", done, total, batch, AT_ONCE, |id| async move {
            (read_show(session, &id).await, id)
        })
        .await?;
        let Some(pumped) = pumped else { return Ok(None) };
        done += pumped.done;
        failed.extend(pumped.failed);
    }
}

pub(super) async fn sync(gateway: &Arc<Gateway>, store: &Store, run: &Run<'_>) -> Result<Option<String>> {
    let runtime = gateway.runtime("tvmaze")?;
    let session = gateway.session(runtime, Mode::Normal);
    let started = Utc::now().timestamp();
    let mut said = Vec::new();
    let since = store.state("changes_since").await?.and_then(|s| s.parse::<i64>().ok());
    let since = since.filter(|since| started - since <= CHANGES_REACH);
    let listed_at = store.state("listed_at").await?.and_then(|s| s.parse::<i64>().ok());
    if let Some(since) = since {
        match changes(&session, store, run, since).await? {
            Some(0) => {}
            Some(n) => said.push(format!("{n} changed shows read again")),
            None => return Ok(None),
        }
        store.set_state("changes_since", &(started - ANSWER_AGE).to_string()).await?;
    }
    let whole_list = since.is_none()
        || listed_at.is_none_or(|at| started - at > LIST_AGAIN)
        || store.state("index_page").await?.is_some();
    if whole_list {
        let Some((listed, began)) = index(&session, store, run).await? else { return Ok(None) };
        said.push(format!("{listed} shows listed"));
        // A show can have changed after its page was made.
        if since.is_none() {
            store.set_state("changes_since", &(began - LIST_AGE).to_string()).await?;
        }
    }
    let Some((read, unread)) = fill(&session, store, run).await? else { return Ok(None) };
    if read > 0 {
        said.push(format!("{read} shows read whole"));
    }
    if unread > 0 {
        said.push(format!("{unread} shows could not be read and are tried again next time"));
    }
    Ok(Some(if said.is_empty() { "nothing had changed".into() } else { said.join(", ") }))
}
