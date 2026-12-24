//! The providers in use: their contexts, how long a failing one is left alone (Bazarr's
//! throttle map), and what is recorded of how each is doing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};
use mediarr_db::sea_orm::sea_query::{Expr, OnConflict};
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use mediarr_db::{Db, Txn};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::entity::provider_status;
use crate::error::{ProviderError, ProviderErrorKind};
use crate::providers::{self, Cx, Provider, ProviderInfo, Tools};
use crate::settings::{ProviderSettings, SubtitleSecrets, SubtitleSettings};

/// Providers whose site has closed. They are still listed, and never asked.
pub const FORCED_OFF: &[&str] = &["shooter"];

/// The time from now until the next local midnight in a zone `offset` hours from UTC,
/// following the EU's summer time when `eu_summer` is set.
fn until_midnight(now: DateTime<Utc>, offset_hours: i64, eu_summer: bool) -> Duration {
    let summer = eu_summer && is_eu_summer(now);
    let offset = offset_hours + i64::from(summer);
    let local = now + chrono::Duration::hours(offset);
    let seconds_today =
        i64::from(local.hour()) * 3600 + i64::from(local.minute()) * 60 + i64::from(local.second());
    Duration::from_secs((86_400 - seconds_today).max(60) as u64)
}

/// Whether summer time is on in the EU: from 01:00 UTC on the last Sunday of March to 01:00
/// UTC on the last Sunday of October.
fn is_eu_summer(now: DateTime<Utc>) -> bool {
    let last_sunday = |month: u32| {
        let next_month = if month == 12 { (now.year() + 1, 1) } else { (now.year(), month + 1) };
        let first_of_next = Utc.with_ymd_and_hms(next_month.0, next_month.1, 1, 1, 0, 0).single();
        first_of_next.map(|d| {
            let last = d - chrono::Duration::days(1);
            last - chrono::Duration::days(i64::from(last.weekday().num_days_from_sunday()))
        })
    };
    match (last_sunday(3), last_sunday(10)) {
        (Some(start), Some(end)) => now >= start && now < end,
        _ => false,
    }
}

fn hours(h: u64) -> Duration {
    Duration::from_secs(h * 3600)
}

fn minutes(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

/// How long a provider is left alone after failing this way.
pub fn throttle_for(provider: &str, kind: ProviderErrorKind, now: DateTime<Utc>) -> Duration {
    use ProviderErrorKind as K;
    let specific = match (provider, kind) {
        ("opensubtitlescom", K::TooManyRequests) => Some(minutes(1)),
        ("opensubtitlescom", K::DownloadLimitExceeded) => Some(hours(6)),
        ("opensubtitlescom", K::Other) => Some(minutes(1)),
        ("addic7ed", K::DownloadLimitExceeded) => Some(hours(3)),
        ("addic7ed", K::TooManyRequests) => Some(minutes(5)),
        ("addic7ed", K::IpAddressBlocked) => Some(hours(1)),
        ("titlovi", K::TooManyRequests) => Some(minutes(5)),
        ("titrari", K::TooManyRequests) => Some(minutes(10)),
        ("titulky", K::TooManyRequests) => Some(minutes(1)),
        ("titulky", K::DownloadLimitExceeded) => Some(until_midnight(now, 1, true)),
        ("legendasdivx", K::TooManyRequests) => Some(hours(3)),
        ("legendasdivx", K::DownloadLimitExceeded | K::IpAddressBlocked | K::SearchLimitReached) => {
            Some(until_midnight(now, 0, true) + hours(1))
        }
        ("whisperai", K::Connection) => Some(minutes(5)),
        ("regielive", K::ApiThrottled) => Some(hours(1)),
        ("regielive", K::TooManyRequests) => Some(minutes(5)),
        ("regielive", K::Other) => Some(minutes(10)),
        ("subsource", K::ApiThrottled) => Some(minutes(10)),
        ("subsource", K::Authentication) => Some(hours(1)),
        ("subsource", K::Forbidden) => Some(minutes(15)),
        ("subsource", K::TooManyRequests) => Some(hours(1)),
        ("prijevodionline", K::Authentication | K::Configuration) => Some(hours(24)),
        ("prijevodionline", K::Forbidden) => Some(hours(1)),
        ("prijevodionline", K::IpAddressBlocked) => Some(hours(6)),
        ("subdl", K::Other) => Some(hours(1)),
        ("subdl", K::DownloadLimitExceeded) => Some(until_midnight(now, 0, false) + minutes(15)),
        ("subdl", K::ApiThrottled) => Some(minutes(15)),
        ("subhd", K::TooManyRequests | K::DownloadLimitExceeded) => Some(minutes(30)),
        _ => None,
    };
    specific.unwrap_or(match kind {
        K::TooManyRequests => hours(1),
        K::DownloadLimitExceeded => hours(3),
        K::ServiceUnavailable => minutes(20),
        K::ApiThrottled => minutes(10),
        K::ParseResponseError => hours(6),
        K::Timeout => hours(1),
        K::Configuration | K::Forbidden | K::Authentication => hours(12),
        _ => minutes(10),
    })
}

/// Failures that throttle only when they keep coming: five within two minutes.
fn counted(kind: ProviderErrorKind) -> bool {
    matches!(
        kind,
        ProviderErrorKind::TooManyRequests
            | ProviderErrorKind::ServiceUnavailable
            | ProviderErrorKind::ApiThrottled
            | ProviderErrorKind::Timeout
    )
}

fn describe(duration: Duration) -> String {
    let minutes = duration.as_secs().div_ceil(60);
    if minutes < 60 {
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    } else {
        let hours = minutes.div_ceil(60);
        format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
    }
}

/// How a provider is doing, for the status screen.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProviderStatus {
    pub provider: String,
    pub name: String,
    pub enabled: bool,
    /// Left alone until then.
    #[schema(required = true)]
    pub throttled_until: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub throttle_reason: Option<String>,
    /// How long it was left alone for: `1 hour`.
    #[schema(required = true)]
    pub throttle_description: Option<String>,
    #[schema(required = true)]
    pub last_error: Option<String>,
    #[schema(required = true)]
    pub last_error_at: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_success_at: Option<DateTime<Utc>>,
    pub searches: i64,
    pub downloads: i64,
    pub failures: i64,
}

/// Makes the provider's status row if there is none yet.
async fn add_row(txn: &Txn, provider: &str) -> crate::Result<()> {
    let row = provider_status::ActiveModel {
        provider: Set(provider.to_string()),
        searches: Set(0),
        downloads: Set(0),
        failures: Set(0),
        ..Default::default()
    };
    provider_status::Entity::insert(row)
        .on_conflict(OnConflict::column(provider_status::Column::Provider).do_nothing().to_owned())
        .exec_without_returning(&**txn)
        .await?;
    Ok(())
}

#[derive(Debug, Default)]
struct Window {
    count: u32,
    until: Option<DateTime<Utc>>,
}

/// The providers' contexts and their state.
#[derive(Debug)]
pub struct Pool {
    db: Db,
    fs: Fs,
    http: HttpClient,
    scratch: std::path::PathBuf,
    contexts: Mutex<HashMap<&'static str, (u64, Arc<Cx>)>>,
    windows: Mutex<HashMap<String, Window>>,
}

/// A fingerprint of what a context was made from, so that it is made again when that changes.
fn fingerprint(
    values: &serde_json::Map<String, serde_json::Value>,
    settings: &SubtitleSettings,
    secrets: &SubtitleSecrets,
    tools: &Tools,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // Everything of the settings that a provider reads from its context.
    let used = (values, &settings.anidb, &settings.captcha, settings.disable_ssl_verify, secrets);
    serde_json::to_string(&used).unwrap_or_default().hash(&mut hasher);
    format!("{tools:?}").hash(&mut hasher);
    hasher.finish()
}

impl Pool {
    pub fn new(db: Db, fs: Fs, http: HttpClient) -> Self {
        let scratch = fs.app_data().join("cache").join("subtitles");
        Self { db, fs, http, scratch, contexts: Mutex::default(), windows: Mutex::default() }
    }

    /// The context of a provider with these settings; kept while they stay the same, so that
    /// sign-ins and cookies last.
    pub fn context(
        &self,
        provider: &dyn Provider,
        config: &ProviderSettings,
        settings: &SubtitleSettings,
        secrets: &SubtitleSecrets,
        tools: &Tools,
    ) -> Arc<Cx> {
        let info = provider.info();
        let mut values = serde_json::Map::new();
        for field in &info.fields {
            values.insert(field.key.clone(), field.default.clone());
        }
        if let Some(saved) = config.providers.get(info.key) {
            for (k, v) in &saved.values {
                values.insert(k.clone(), v.clone());
            }
        }
        let print = fingerprint(&values, settings, secrets, tools);
        let mut contexts = self.contexts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((existing, cx)) = contexts.get(info.key)
            && *existing == print
        {
            return cx.clone();
        }
        let cx = Arc::new(Cx {
            key: info.key,
            http: self.http.clone(),
            clients: Mutex::default(),
            read_posts: info.read_posts,
            values,
            fs: self.fs.clone(),
            settings: settings.clone(),
            secrets: secrets.clone(),
            tools: tools.clone(),
            state: tokio::sync::Mutex::default(),
            scratch: self.scratch.join(info.key),
            last_call: tokio::sync::Mutex::default(),
        });
        contexts.insert(info.key, (print, cx.clone()));
        cx
    }

    /// Forgets a provider's sign-in and cookies.
    pub fn reset_context(&self, key: &str) {
        self.contexts.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| *k != key);
    }

    /// The providers left alone at the moment, and until when.
    pub async fn throttled(&self) -> crate::Result<HashMap<String, DateTime<Utc>>> {
        let now = Utc::now();
        Ok(provider_status::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .filter_map(|r| r.throttled_until.filter(|u| *u > now).map(|u| (r.provider, u)))
            .collect())
    }

    /// Records a search or download that worked.
    pub async fn succeeded(&self, provider: &str, download: bool) -> crate::Result<()> {
        use mediarr_db::sea_orm::sea_query::ExprTrait;
        use provider_status::Column;
        let counter = if download { Column::Downloads } else { Column::Searches };
        self.db
            .write(|txn| async move {
                add_row(&txn, provider).await?;
                provider_status::Entity::update_many()
                    .col_expr(counter, Expr::col(counter).add(1))
                    .col_expr(Column::LastSuccessAt, Expr::value(Some(mediarr_db::now())))
                    .filter(Column::Provider.eq(provider))
                    .exec(&*txn)
                    .await?;
                Ok::<_, crate::Error>(())
            })
            .await
    }

    /// Records a failure and leaves the provider alone for as long as the failure calls for;
    /// not at all when only one subtitle could not be had. A request that safe mode or another
    /// guard did not let out is no failure of the provider and is not recorded. Returns until
    /// when, when it is left alone.
    pub async fn failed(&self, error: &ProviderError) -> crate::Result<Option<DateTime<Utc>>> {
        // How a refusal of the HTTP gate reads.
        if error.message.contains("refused by guard ") {
            return Ok(None);
        }
        let now = Utc::now();
        let throttle = if error.kind == ProviderErrorKind::SubtitleUnavailable {
            false
        } else if counted(error.kind) {
            let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
            let window = windows.entry(error.provider.clone()).or_default();
            if window.until.is_none_or(|u| u <= now) {
                *window = Window { count: 0, until: Some(now + chrono::Duration::seconds(120)) };
            }
            window.count += 1;
            if window.count >= 5 {
                windows.remove(&error.provider);
                true
            } else {
                false
            }
        } else {
            true
        };
        let pause = throttle.then(|| {
            let duration = throttle_for(&error.provider, error.kind, now);
            let end =
                now + chrono::Duration::from_std(duration).unwrap_or_else(|_| chrono::Duration::hours(1));
            (end, describe(duration))
        });
        // A failed request is reported with its whole address, and some carry a key there.
        let cause = mediarr_core::logs::cleanse(&error.message);
        let message = format!("{}: {cause}", error.kind.as_str());
        let (message, set) = (&message, &pause);
        self.db
            .write(|txn| async move {
                use mediarr_db::sea_orm::sea_query::ExprTrait;
                use provider_status::Column;
                add_row(&txn, &error.provider).await?;
                provider_status::Entity::update_many()
                    .col_expr(Column::Failures, Expr::col(Column::Failures).add(1))
                    .col_expr(Column::LastError, Expr::value(Some(message.clone())))
                    .col_expr(Column::LastErrorAt, Expr::value(Some(mediarr_db::now())))
                    .filter(Column::Provider.eq(error.provider.as_str()))
                    .exec(&*txn)
                    .await?;
                if let Some((end, description)) = set {
                    // A longer pause that another request brought about meanwhile stays.
                    let row = provider_status::Entity::find_by_id(error.provider.clone()).one(&*txn).await?;
                    if row.and_then(|r| r.throttled_until).is_none_or(|until| until < *end) {
                        provider_status::Entity::update_many()
                            .col_expr(Column::ThrottledUntil, Expr::value(Some(*end)))
                            .col_expr(Column::ThrottleReason, Expr::value(Some(error.kind.as_str())))
                            .col_expr(Column::ThrottleDescription, Expr::value(Some(description.clone())))
                            .filter(Column::Provider.eq(error.provider.as_str()))
                            .exec(&*txn)
                            .await?;
                    }
                }
                Ok::<_, crate::Error>(())
            })
            .await?;
        if let Some((end, _)) = &pause {
            tracing::warn!(provider = %error.provider, reason = error.kind.as_str(), until = %end, "subtitle provider throttled: {cause}");
            self.reset_context(&error.provider);
        }
        Ok(pause.map(|(end, _)| end))
    }

    /// Lets a provider, or every provider, be used again at once.
    pub async fn reset(&self, provider: Option<&str>) -> crate::Result<()> {
        for row in provider_status::Entity::find().all(self.db.conn()).await? {
            if provider.is_some_and(|p| p != row.provider) || row.throttled_until.is_none() {
                continue;
            }
            let mut active: provider_status::ActiveModel = row.into();
            active.throttled_until = Set(None);
            active.throttle_reason = Set(None);
            active.throttle_description = Set(None);
            active.update(self.db.conn()).await?;
        }
        Ok(())
    }

    /// How every provider is doing.
    pub async fn status(&self, config: &ProviderSettings) -> crate::Result<Vec<SubtitleProviderStatus>> {
        let rows: HashMap<String, provider_status::Model> = provider_status::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(|r| (r.provider.clone(), r))
            .collect();
        let now = Utc::now();
        Ok(providers::all()
            .iter()
            .map(|p| {
                let info: ProviderInfo = p.info();
                let row = rows.get(info.key);
                let throttled = row.and_then(|r| r.throttled_until).filter(|u| *u > now);
                SubtitleProviderStatus {
                    provider: info.key.to_string(),
                    name: info.name.to_string(),
                    enabled: config.providers.get(info.key).is_some_and(|c| c.enabled),
                    throttled_until: throttled,
                    throttle_reason: throttled.and(row.and_then(|r| r.throttle_reason.clone())),
                    throttle_description: throttled.and(row.and_then(|r| r.throttle_description.clone())),
                    last_error: row.and_then(|r| r.last_error.clone()),
                    last_error_at: row.and_then(|r| r.last_error_at),
                    last_success_at: row.and_then(|r| r.last_success_at),
                    searches: row.map(|r| r.searches).unwrap_or(0),
                    downloads: row.map(|r| r.downloads).unwrap_or(0),
                    failures: row.map(|r| r.failures).unwrap_or(0),
                }
            })
            .collect())
    }
}
