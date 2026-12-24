//! Renewing a sign-in that is about to run out.
//!
//! A service can take a renewal token only once and answer with the next one. What a renewal
//! gives is therefore stored at once in the saved list it is for, whatever comes of the
//! reading it was made for, and only one renewal is made at a time.

use chrono::{DateTime, Duration as Span, Utc};
use serde_json::{Map, Value};

use super::Context;
use super::util::{int, string};
use crate::error::{Error, Result};
use crate::fields::text;
use crate::store::Store;

/// The saved list something is read for: where its sign-in is kept.
#[derive(Debug, Clone)]
pub struct SavedList {
    pub store: Store,
    pub id: i64,
    /// The renewal token the list had when the reading began.
    pub refresh_token: String,
}

/// A service that gives a new access token for a renewal token.
#[async_trait::async_trait]
pub trait Renewal: Send + Sync + 'static {
    /// The settings that hold the new tokens (see [`tokens_of`]); `None` when the list can
    /// be read with what it has.
    async fn renew(&self, cx: &Context, s: &Value) -> Result<Option<Map<String, Value>>>;
}

/// The settings a token answer gives; `None` when it holds no access token.
pub fn tokens_of(answer: &Value, lifetime: i64) -> Option<Map<String, Value>> {
    let access = string(&answer["access_token"]);
    if access.is_empty() {
        return None;
    }
    let mut out = Map::new();
    out.insert("accessToken".into(), access.into());
    let refresh = string(&answer["refresh_token"]);
    if !refresh.is_empty() {
        out.insert("refreshToken".into(), refresh.into());
    }
    let seconds = int(&answer["expires_in"]).unwrap_or(lifetime);
    out.insert("expires".into(), (Utc::now() + Span::seconds(seconds)).to_rfc3339().into());
    Some(out)
}

/// Whether the access token has to be renewed, and can be.
fn runs_out(s: &Value) -> bool {
    let expires = DateTime::parse_from_rfc3339(text(s, "expires")).ok();
    let good = !text(s, "accessToken").is_empty()
        && expires.is_some_and(|e| e.with_timezone(&Utc) > Utc::now() + Span::minutes(5));
    !text(s, "refreshToken").is_empty() && !good
}

/// The settings with an access token that is good for the next minutes, and the tokens that
/// were renewed for it when no saved list keeps them.
pub async fn current(cx: &Context, s: &Value, service: impl Renewal) -> Result<(Value, Map<String, Value>)> {
    if !runs_out(s) {
        return Ok((s.clone(), Map::new()));
    }
    let (cx, mut s) = (cx.clone(), s.clone());
    // On its own: the request this is done for ends when the browser that made it goes away,
    // and the new tokens must not be lost with it.
    let renewed = tokio::spawn(async move {
        let _turn = cx.renewing.lock().await;
        // Another reading may have renewed it while this one waited.
        if let Some(list) = &cx.saved
            && text(&s, "refreshToken") == list.refresh_token
            && let Some(held) = list.store.tokens(list.id).await?
            && held.get("refreshToken").and_then(Value::as_str) != Some(list.refresh_token.as_str())
        {
            put(&mut s, &held);
        }
        if !runs_out(&s) {
            return Ok((s, Map::new()));
        }
        let Some(tokens) = service.renew(&cx, &s).await? else { return Ok((s, Map::new())) };
        let kept = match &cx.saved {
            Some(list) => list.store.put_tokens(list.id, text(&s, "refreshToken"), &tokens).await?,
            None => false,
        };
        put(&mut s, &tokens);
        Ok((s, if kept { Map::new() } else { tokens }))
    });
    renewed.await.map_err(|e| Error::Internal(format!("the sign-in could not be renewed: {e}")))?
}

fn put(settings: &mut Value, tokens: &Map<String, Value>) {
    if let Some(map) = settings.as_object_mut() {
        map.extend(tokens.clone());
    }
}
