//! The indexers as an extension of the core: their tables, their service, and what they run
//! (health checks, housekeeping, commands).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mediarr_core::Core;
use mediarr_core::commands::{CommandContext, CommandHandler};
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};

use crate::cardigann;
use crate::http::IndexerHttp;
use crate::service::{Catalog, IndexerResource, IndexerSettings, IndexerUse, Indexers};
use crate::store::{self, indexer_status};

/// The folder custom definitions are read from, below the application's data.
pub const CUSTOM_DEFINITIONS: &str = "Definitions/Custom";

/// Attaches the indexers to the core.
#[derive(Debug, Default)]
pub struct IndexersExtension;

/// Reads the custom definitions: every `.yml` file of the folder.
pub async fn custom_definitions(core: &Core) -> Vec<(String, String)> {
    let dir: PathBuf = core.fs().app_data().join(CUSTOM_DEFINITIONS);
    let mut out = Vec::new();
    let Ok(entries) = core.fs().read_dir(&dir).await else { return out };
    for entry in entries {
        let path = entry.path.clone();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
        if !name.ends_with(".yml") {
            continue;
        }
        match core.fs().read_to_string(&path).await {
            Ok(text) => out.push((name, text)),
            Err(e) => {
                tracing::warn!(file = %path.display(), error = %e, "a custom definition could not be read")
            }
        }
    }
    out
}

#[async_trait::async_trait]
impl Extension for IndexersExtension {
    fn name(&self) -> &'static str {
        "indexers"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        store::migrations()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        core.settings().register::<IndexerSettings>();
        let catalog = Catalog::new(custom_definitions(core).await);
        for entry in catalog.entries() {
            if let Err(e) = &entry.definition {
                tracing::warn!(file = %e.file, problems = %e.problems.join("; "), "a definition does not follow the schema and is not offered");
            }
        }
        let indexers = Indexers::new(
            core.db().clone(),
            core.events().clone(),
            core.tags().clone(),
            core.settings().clone(),
            IndexerHttp::new(core.http().clone()),
            catalog,
        );
        indexers.set_uses(
            core.media_types()
                .modules()
                .filter_map(|m| {
                    m.declarations().get::<IndexerUse>().map(|u| (m.descriptor().id, (*u).clone()))
                })
                .collect(),
        );
        indexers.default_profile().await?;
        if !core.fs().safe_mode() {
            indexers.ensure_secret().await?;
        }
        let service = Arc::new(indexers);
        core.health().register(Arc::new(StatusCheck { indexers: service.clone(), long_term: false }));
        core.health().register(Arc::new(StatusCheck { indexers: service.clone(), long_term: true }));
        core.health().register(Arc::new(NoDefinitionCheck { indexers: service.clone() }));
        core.health().register(Arc::new(VipCheck { indexers: service.clone(), expired: false }));
        core.health().register(Arc::new(VipCheck { indexers: service.clone(), expired: true }));
        core.health().register(Arc::new(OutdatedCheck { indexers: service.clone() }));
        core.health().register(Arc::new(GlobalProxyCheck { core: core.clone(), indexers: service.clone() }));
        core.health().register(Arc::new(EnabledCheck { indexers: service.clone() }));
        core.health().register(Arc::new(UsableCheck { indexers: service.clone(), rss: true }));
        core.health().register(Arc::new(UsableCheck { indexers: service.clone(), rss: false }));
        core.health().register(Arc::new(JackettAllCheck { indexers: service.clone() }));
        core.health().register(Arc::new(ProxyCheck { indexers: service.clone() }));
        core.housekeeping().register(Arc::new(HistoryJob { indexers: service.clone() }));
        core.housekeeping().register(Arc::new(FutureStatusJob { db: core.db().clone() }));
        core.housekeeping().register(Arc::new(OrphansJob { indexers: service.clone() }));
        core.commands().register(Arc::new(CleanUpHistory { indexers: service.clone() }))?;
        core.commands().register(Arc::new(ClearHistory { indexers: service.clone() }))?;
        core.commands().register(Arc::new(TestIndexers { indexers: service.clone() }))?;
        core.commands()
            .register(Arc::new(UpdateDefinitions { indexers: service.clone(), core: core.clone() }))?;
        core.commands().register(Arc::new(ClearIndexerCache { indexers: service.clone() }))?;
        core.scheduler()
            .register(TaskDefinition::every("CleanUpIndexerHistory", Duration::from_secs(24 * 3600)))?;
        core.scheduler()
            .register(TaskDefinition::every("IndexerDefinitionUpdate", Duration::from_secs(24 * 3600)))?;
        core.scheduler().register(TaskDefinition::every("ClearIndexerCache", Duration::from_secs(5 * 60)))?;
        core.provide(service);
        Ok(())
    }
}

/// Indexers left alone after failing; with `long_term`, those failing for six hours or more.
#[derive(Debug)]
struct StatusCheck {
    indexers: Arc<Indexers>,
    long_term: bool,
}

#[async_trait::async_trait]
impl HealthCheck for StatusCheck {
    fn name(&self) -> &'static str {
        if self.long_term { "IndexerLongTermStatusCheck" } else { "IndexerStatusCheck" }
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer", "indexerStatus"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        let now = Utc::now();
        let enabled: Vec<_> = list.iter().filter(|i| i.enable).collect();
        let failing: Vec<&str> = enabled
            .iter()
            .filter(|i| {
                i.status.as_ref().is_some_and(|s| {
                    if self.long_term {
                        s.initial_failure.is_some_and(|f| now - f > chrono::Duration::hours(6))
                            && s.escalation_level > 0
                    } else {
                        s.disabled_till.is_some_and(|d| d > now)
                    }
                })
            })
            .map(|i| i.name.as_str())
            .collect();
        if failing.is_empty() {
            return Vec::new();
        }
        let all = failing.len() == enabled.len();
        let what = if self.long_term { "for more than 6 hours" } else { "because they failed" };
        let message = if all {
            format!("All indexers are unavailable {what}")
        } else {
            format!("Indexers unavailable {what}: {}", failing.join(", "))
        };
        vec![HealthIssue::new(if all { Level::Error } else { Level::Warning }, message)]
    }
}

/// Indexers whose definition is gone.
#[derive(Debug)]
struct NoDefinitionCheck {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for NoDefinitionCheck {
    fn name(&self) -> &'static str {
        "IndexerNoDefinitionCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        let missing: Vec<&IndexerResource> = list.iter().filter(|i| i.definition_missing).collect();
        if missing.is_empty() {
            return Vec::new();
        }
        let names: Vec<&str> = missing.iter().map(|i| i.name.as_str()).collect();
        let mut message = format!(
            "Indexers have no definition and will not work: {}. Delete them, or put their definition back in the folder {CUSTOM_DEFINITIONS} of the data directory",
            names.join(", ")
        );
        let mut files: Vec<String> = missing
            .iter()
            .filter_map(|i| i.definition.as_deref())
            .filter(|d| cardigann::NOT_BUNDLED.contains(d))
            .map(|d| format!("{d}.yml"))
            .collect();
        files.sort();
        files.dedup();
        if !files.is_empty() {
            message.push_str(&format!(". Not bundled for licence reasons: {}", files.join(", ")));
        }
        vec![HealthIssue::new(Level::Error, message)]
    }
}

/// VIP accounts that end within a week, or (with `expired`) have ended.
#[derive(Debug)]
struct VipCheck {
    indexers: Arc<Indexers>,
    expired: bool,
}

#[async_trait::async_trait]
impl HealthCheck for VipCheck {
    fn name(&self) -> &'static str {
        if self.expired { "IndexerVIPExpiredCheck" } else { "IndexerVIPCheck" }
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        let today = Utc::now().date_naive();
        let mut ending = Vec::new();
        let mut ended = Vec::new();
        for i in list.iter().filter(|i| i.enable) {
            let Some(date) = i
                .fields
                .iter()
                .find(|f| f.name == "vipExpiration")
                .and_then(|f| f.value.as_str())
                .and_then(|v| chrono::NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d").ok())
            else {
                continue;
            };
            if date < today {
                ended.push(i.name.as_str());
            } else if date - today <= chrono::Duration::days(7) {
                ending.push(i.name.as_str());
            }
        }
        let mut out = Vec::new();
        if !self.expired && !ending.is_empty() {
            out.push(HealthIssue::new(
                Level::Warning,
                format!("The VIP status of these indexers ends within a week: {}", ending.join(", ")),
            ));
        }
        if self.expired && !ended.is_empty() {
            out.push(HealthIssue::new(
                Level::Error,
                format!("The VIP status of these indexers has ended: {}", ended.join(", ")),
            ));
        }
        out
    }
}

/// No indexer can take part in RSS sync, or in automatic searches: upstream's IndexerRssCheck
/// and IndexerSearchCheck.
#[derive(Debug)]
struct UsableCheck {
    indexers: Arc<Indexers>,
    /// RSS sync when true, automatic searches when false.
    rss: bool,
}

#[async_trait::async_trait]
impl HealthCheck for UsableCheck {
    fn name(&self) -> &'static str {
        if self.rss { "IndexerRssCheck" } else { "IndexerSearchCheck" }
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer", "indexerStatus", "appProfile"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        let Ok(profiles) = self.indexers.profiles().await else { return Vec::new() };
        let enabled: Vec<_> = list.into_iter().filter(|i| i.enable).collect();
        if enabled.is_empty() {
            // The indexer check says that no indexer is enabled.
            return Vec::new();
        }
        let takes_part = |i: &&crate::service::IndexerResource| {
            let profile = profiles.iter().find(|p| p.id == i.app_profile_id);
            if self.rss {
                i.supports_rss && profile.is_none_or(|p| p.enable_rss)
            } else {
                i.supports_search && profile.is_none_or(|p| p.enable_automatic_search)
            }
        };
        let usable: Vec<_> = enabled.iter().filter(takes_part).collect();
        let what = if self.rss { "RSS sync" } else { "automatic searches" };
        if usable.is_empty() {
            let outcome = if self.rss {
                "new releases are not grabbed automatically"
            } else {
                "nothing is searched for automatically"
            };
            return vec![HealthIssue::new(
                Level::Warning,
                format!("No indexer takes part in {what} (see the indexers' app profiles), so {outcome}"),
            )];
        }
        let now = Utc::now();
        if usable.iter().all(|i| i.status.as_ref().and_then(|s| s.disabled_till).is_some_and(|t| t > now)) {
            return vec![HealthIssue::new(
                Level::Warning,
                format!(
                    "Every indexer that takes part in {what} is unavailable for now because of recent failures"
                ),
            )];
        }
        Vec::new()
    }
}

/// Torznab indexers that point at Jackett's "all" endpoint, which gives poor results and
/// cannot be told apart per tracker (upstream's IndexerJackettAllCheck).
#[derive(Debug)]
struct JackettAllCheck {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for JackettAllCheck {
    fn name(&self) -> &'static str {
        "IndexerJackettAllCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        const ALL: [&str; 2] = ["/torznab/all/api", "/api/v2.0/indexers/all/results/torznab"];
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        let text = |i: &crate::service::IndexerResource, name: &str| -> String {
            i.fields
                .iter()
                .find(|f| f.name == name)
                .and_then(|f| f.value.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
        };
        let names: Vec<String> = list
            .iter()
            .filter(|i| i.enable && i.implementation.eq_ignore_ascii_case("Torznab"))
            .filter(|i| {
                let (base, path) = (text(i, "baseUrl"), text(i, "apiPath"));
                ALL.iter().any(|all| base.contains(all) || path.contains(all))
            })
            .map(|i| i.name.clone())
            .collect();
        if names.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!(
                "These indexers use Jackett's \"all\" endpoint, which is not supported; add each tracker on its own: {}",
                names.join(", ")
            ),
        )]
    }
}

/// Indexers that exist but are all disabled.
#[derive(Debug)]
struct EnabledCheck {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for EnabledCheck {
    fn name(&self) -> &'static str {
        "IndexerCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(list) = self.indexers.list().await else { return Vec::new() };
        if !list.is_empty() && list.iter().all(|i| !i.enable) {
            return vec![HealthIssue::new(
                Level::Warning,
                "No indexer is enabled, so nothing can be searched",
            )];
        }
        Vec::new()
    }
}

/// Proxies that do not answer.
#[derive(Debug)]
struct ProxyCheck {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for ProxyCheck {
    fn name(&self) -> &'static str {
        "IndexerProxyStatusCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexerProxy"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(proxies) = self.indexers.proxies().await else { return Vec::new() };
        let mut failing = Vec::new();
        for p in proxies {
            if self.indexers.test_saved_proxy(p.id).await.is_ok_and(|r| !r.ok) {
                failing.push(p.name);
            }
        }
        if failing.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(Level::Error, format!("Indexer proxies unavailable: {}", failing.join(", ")))]
    }
}

/// Indexers upstream retired: obsolete native ones and those on a blocklisted definition.
#[derive(Debug)]
struct OutdatedCheck {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for OutdatedCheck {
    fn name(&self) -> &'static str {
        "OutdatedDefinitionCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(names) = self.indexers.outdated().await else { return Vec::new() };
        if names.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!(
                "These indexers are obsolete and will stop working: {}. Delete them and add the indexer again from the list",
                names.join(", ")
            ),
        )]
    }
}

/// The proxy set for all outbound requests: its host must resolve, and a request through it to
/// an indexer's site must be carried.
#[derive(Debug)]
struct GlobalProxyCheck {
    core: Core,
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HealthCheck for GlobalProxyCheck {
    fn name(&self) -> &'static str {
        "ProxyCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let settings = self.core.settings().get::<mediarr_core::proxy::ProxySettings>();
        let Some(proxy) = settings.outbound() else { return Vec::new() };
        if self.core.http().policy().connect_addresses(&proxy.host).await.is_err() {
            return vec![HealthIssue::new(
                Level::Error,
                format!("The address of the proxy host {} could not be resolved", proxy.host),
            )];
        }
        match self.indexers.test_outbound(&proxy).await {
            Ok(result) if !result.ok => {
                vec![HealthIssue::new(Level::Error, format!("The proxy does not work: {}", result.message))]
            }
            _ => Vec::new(),
        }
    }
}

/// Removes the status and history of indexers that were deleted.
#[derive(Debug)]
struct OrphansJob {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HousekeepingJob for OrphansJob {
    fn name(&self) -> &'static str {
        "orphaned indexer status and history"
    }

    async fn run(&self) -> Result<String, String> {
        let (statuses, history) = self.indexers.clean_orphans().await.map_err(|e| e.to_string())?;
        Ok(format!("removed {statuses} statuses and {history} history entries"))
    }
}

/// Removes history older than the retention period.
#[derive(Debug)]
struct HistoryJob {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl HousekeepingJob for HistoryJob {
    fn name(&self) -> &'static str {
        "indexer history"
    }

    async fn run(&self) -> Result<String, String> {
        let removed = self.indexers.clean_history().await.map_err(|e| e.to_string())?;
        Ok(format!("removed {removed} entries"))
    }
}

/// Status times in the future (a clock that was wrong) are brought back to now.
#[derive(Debug)]
struct FutureStatusJob {
    db: mediarr_db::Db,
}

#[async_trait::async_trait]
impl HousekeepingJob for FutureStatusJob {
    fn name(&self) -> &'static str {
        "indexer status times"
    }

    async fn run(&self) -> Result<String, String> {
        let now = Utc::now();
        let rows = indexer_status::Entity::find().all(self.db.conn()).await.map_err(|e| e.to_string())?;
        let mut fixed = 0;
        for row in rows {
            let future = |t: Option<chrono::DateTime<Utc>>| t.is_some_and(|t| t > now);
            let back_off_end = row.disabled_till.map(|d| d - now);
            let too_far = back_off_end
                .is_some_and(|d| d > chrono::Duration::seconds(store::BACK_OFF[store::BACK_OFF.len() - 1]));
            if !(future(row.initial_failure) || future(row.most_recent_failure) || too_far) {
                continue;
            }
            let mut active: indexer_status::ActiveModel = row.clone().into();
            if future(row.initial_failure) {
                active.initial_failure = Set(Some(now));
            }
            if future(row.most_recent_failure) {
                active.most_recent_failure = Set(Some(now));
            }
            if too_far {
                active.disabled_till =
                    Set(Some(now + chrono::Duration::seconds(store::BACK_OFF[store::BACK_OFF.len() - 1])));
            }
            active.update(self.db.conn()).await.map_err(|e| e.to_string())?;
            fixed += 1;
        }
        Ok(format!("fixed {fixed} statuses"))
    }
}

/// Removes indexer history older than the retention period.
#[derive(Debug)]
struct CleanUpHistory {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl CommandHandler for CleanUpHistory {
    fn name(&self) -> &'static str {
        "CleanUpIndexerHistory"
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let removed = self.indexers.clean_history().await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Removed {removed} history entries")))
    }
}

/// Removes all indexer history.
#[derive(Debug)]
struct ClearHistory {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl CommandHandler for ClearHistory {
    fn name(&self) -> &'static str {
        "ClearIndexerHistory"
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let removed = self.indexers.clear_history().await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Removed {removed} history entries")))
    }
}

/// Tests every enabled indexer.
#[derive(Debug)]
struct TestIndexers {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl CommandHandler for TestIndexers {
    fn name(&self) -> &'static str {
        "TestIndexers"
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        ctx.progress("Testing indexers").await;
        let results = self.indexers.test_all().await.map_err(|e| e.to_string())?;
        let failed = results.iter().filter(|(_, r)| !r.ok).count();
        Ok(Some(format!("{} indexers tested, {failed} failed", results.len())))
    }
}

/// Reads the definitions again: the bundled ones and the custom folder. Definitions are never
/// downloaded; a changed or added custom definition is taken up without a restart.
#[derive(Debug)]
struct UpdateDefinitions {
    indexers: Arc<Indexers>,
    core: Core,
}

#[async_trait::async_trait]
impl CommandHandler for UpdateDefinitions {
    fn name(&self) -> &'static str {
        "IndexerDefinitionUpdate"
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        ctx.progress("Reading the indexer definitions").await;
        let catalog = Catalog::new(custom_definitions(&self.core).await);
        let mut usable = 0;
        let mut custom = 0;
        for entry in catalog.entries() {
            match &entry.definition {
                Ok(_) => {
                    usable += 1;
                    if entry.custom {
                        custom += 1;
                    }
                }
                Err(e) => {
                    tracing::warn!(file = %e.file, problems = %e.problems.join("; "), "a definition does not follow the schema and is not offered")
                }
            }
        }
        self.indexers.set_catalog(catalog);
        Ok(Some(format!("{usable} definitions read, {custom} of them custom")))
    }
}

/// Forgets what built indexers learned while running, as upstream clears its expired caches.
#[derive(Debug)]
struct ClearIndexerCache {
    indexers: Arc<Indexers>,
}

#[async_trait::async_trait]
impl CommandHandler for ClearIndexerCache {
    fn name(&self) -> &'static str {
        "ClearIndexerCache"
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let n = self.indexers.clear_cache();
        Ok(Some(format!("{n} built indexers forgotten")))
    }
}
