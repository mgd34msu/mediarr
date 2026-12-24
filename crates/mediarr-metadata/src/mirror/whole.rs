//! Sources copied whole: TheXEM's numbering and scene names, and the anime lists. Each
//! answer the provider gives is kept under its own address, as it came, and the copy is read
//! again in full at every update.

use std::sync::Arc;

use chrono::{DateTime, Utc};

use super::Run;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Mode};
use crate::gateway::Gateway;
use crate::providers::{animelists, thexem};
use mediarr_db::copy::Store;

pub(super) async fn answer(store: &Store, key: &str) -> Result<Option<(String, DateTime<Utc>)>> {
    Ok(store.doc(key).await?)
}

pub(super) async fn keep(store: &Store, key: &str, body: &str) -> Result<()> {
    Ok(store.put_doc(key, body).await?)
}

async fn take(gateway: &Arc<Gateway>, source: &str, store: &Store, ask: &Ask) -> Result<String> {
    let runtime = gateway.runtime(source)?;
    let session = gateway.session(runtime, Mode::Normal);
    let bytes = session.fetch_raw(ask, true).await?;
    let body = String::from_utf8(bytes)
        .map_err(|_| Error::Internal(format!("{} did not answer with text", ask.key())))?;
    store.put_doc(&ask.key(), &body).await?;
    Ok(body)
}

pub(super) async fn sync(gateway: &Arc<Gateway>, store: &Store, run: &Run<'_>) -> Result<Option<String>> {
    match run.source {
        "animelists" => {
            run.report("reading the anime list", 0, 1);
            let body = take(gateway, "animelists", store, &animelists::list_ask()?).await?;
            Ok(Some(format!("the anime list was read ({} KB)", body.len() / 1024)))
        }
        "thexem" => {
            run.report("reading the list of series", 0, 0);
            let havemap = take(gateway, "thexem", store, &thexem::havemap_ask()?).await?;
            let value: serde_json::Value = serde_json::from_str(&havemap)
                .map_err(|e| Error::Internal(format!("TheXEM's list of series is not JSON: {e}")))?;
            let ids = thexem::mapped_ids(value)?;
            take(gateway, "thexem", store, &thexem::names_ask()?).await?;
            let total = ids.len() as u64;
            let mut failed = 0;
            // An update that was stopped goes on from where it was: what it read is kept.
            let since: DateTime<Utc> = match store.state("pass_started").await?.and_then(|at| at.parse().ok())
            {
                Some(at) => at,
                None => {
                    let now = Utc::now();
                    store.set_state("pass_started", &now.to_rfc3339()).await?;
                    now
                }
            };
            for (done, id) in ids.iter().enumerate() {
                if run.stopped() {
                    return Ok(None);
                }
                run.report("reading the numbering of each series", done as u64, total);
                let ask = thexem::all_ask(id)?;
                if store.doc(&ask.key()).await?.is_some_and(|(_, at)| at >= since) {
                    continue;
                }
                match take(gateway, "thexem", store, &ask).await {
                    Ok(_) => {}
                    Err(Error::NotFound(_)) => {}
                    Err(error @ (Error::Unreachable { .. } | Error::KeyRejected { .. })) => {
                        return Err(error);
                    }
                    Err(error) => {
                        failed += 1;
                        tracing::debug!(id, %error, "TheXEM's numbering of a series could not be read");
                    }
                }
            }
            store.clear_state("pass_started").await?;
            Ok(Some(if failed == 0 {
                format!("the numbering of {total} series was read")
            } else {
                format!("the numbering of {} of {total} series was read", total - failed)
            }))
        }
        other => Err(Error::Internal(format!("{other} is not copied whole"))),
    }
}
