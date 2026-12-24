//! Health checks of the download clients (upstream `DownloadClientCheck`,
//! `DownloadClientStatusCheck`, `DownloadClientRemovesCompletedDownloadsCheck`,
//! `DownloadClientRootFolderCheck`, `DownloadClientSortingCheck`, `ImportMechanismCheck`,
//! `RemotePathMappingCheck`), and one for categories the client does not have.
//!
//! The checks that need the clients' own answers share one round of questions, kept for a
//! few minutes ([`Probe`]) unless every check is run or a client goes away or comes back; only
//! reading requests are sent.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::OnceCell;
use tokio::task::JoinSet;

use mediarr_core::health::{HealthCheck, HealthIssue, Level};

use crate::error::Result;
use crate::model::ClientStatus;
use crate::paths;
use crate::service::Downloads;
use crate::store::Stored;

/// How long the clients' answers are used before they are asked again.
const PROBE_LIFE: Duration = Duration::from_secs(5 * 60);

/// How long one client may take to answer everything it is asked. Less than a health check may
/// take, so that a client that never answers is named instead of the check.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

/// One round of questions to the clients: the first check that needs the answers asks, and the
/// others wait for the same ones.
pub(crate) type ProbeRound = Arc<OnceCell<(Instant, Vec<Probe>)>>;

const TRIGGERS: &[&str] = &["downloadClient", "remotePathMapping", "rootFolder", "settings", "queue"];

/// What one enabled client said about itself.
#[derive(Debug, Clone)]
pub struct Probe {
    pub client_id: i64,
    pub name: String,
    pub host: String,
    pub answer: std::result::Result<Answer, String>,
}

#[derive(Debug, Clone)]
pub struct Answer {
    pub status: ClientStatus,
    /// The categories the client has, when it has and lists them.
    pub categories: Option<Vec<String>>,
    /// The categories Mediarr's downloads go to, by scope label.
    pub configured: Vec<(String, String)>,
}

impl Downloads {
    /// The enabled clients' answers, asked again when older than a few minutes.
    pub async fn probe(&self) -> Vec<Probe> {
        let round = {
            let mut round = self.inner.probe.lock().unwrap_or_else(|e| e.into_inner());
            if round.get().is_some_and(|(at, _)| at.elapsed() >= PROBE_LIFE) {
                *round = ProbeRound::default();
            }
            round.clone()
        };
        match round.get_or_try_init(|| self.ask_clients()).await {
            Ok((_, probes)) => probes.clone(),
            Err(error) => {
                tracing::warn!(%error, "the download clients could not be read for the health checks");
                Vec::new()
            }
        }
    }

    /// Has the clients asked again at the next health check. A round that is still waiting for
    /// its answers is left to those who wait for it.
    pub(crate) fn forget_probe(&self) {
        *self.inner.probe.lock().unwrap_or_else(|e| e.into_inner()) = ProbeRound::default();
    }

    /// Has the clients asked again when one that answered fails now, or one that did not does.
    pub(crate) fn heard_from(&self, id: i64, answers: bool) {
        let mut round = self.inner.probe.lock().unwrap_or_else(|e| e.into_inner());
        let known = round.get().and_then(|(_, probes)| probes.iter().find(|p| p.client_id == id));
        if known.is_some_and(|probe| probe.answer.is_ok() != answers) {
            *round = ProbeRound::default();
        }
    }

    /// Asks every enabled client, all at the same time.
    async fn ask_clients(&self) -> Result<(Instant, Vec<Probe>)> {
        let mut asked = JoinSet::new();
        let clients = self.stored_clients().await?;
        for (place, stored) in clients.into_iter().filter(|c| c.row.enable).enumerate() {
            let downloads = self.clone();
            asked.spawn(async move { (place, downloads.ask_client(&stored).await) });
        }
        let mut probes = asked.join_all().await;
        probes.sort_by_key(|(place, _)| *place);
        Ok((Instant::now(), probes.into_iter().map(|(_, probe)| probe).collect()))
    }

    async fn ask_client(&self, stored: &Stored) -> Probe {
        let questions = async {
            let client = self.instance(stored).await?;
            let status = client.status().await?;
            let categories = client.categories().await.ok().flatten();
            Ok(Answer { status, categories, configured: client.configured_categories() })
        };
        let answer = match tokio::time::timeout(PROBE_LIMIT, questions).await {
            Ok(answer) => answer.map_err(|error: crate::Error| error.to_string()),
            Err(_) => {
                Err(format!("{} did not answer within {} seconds", stored.row.name, PROBE_LIMIT.as_secs()))
            }
        };
        Probe { client_id: stored.row.id, name: stored.row.name.clone(), host: self.host_of(stored), answer }
    }
}

/// No client is set up, or one cannot be reached.
#[derive(Debug)]
pub struct DownloadClientCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for DownloadClientCheck {
    fn name(&self) -> &'static str {
        "DownloadClientCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let probes = self.0.probe().await;
        if probes.is_empty() {
            return vec![HealthIssue::new(
                Level::Warning,
                "No download client is available. Add one under Settings › Download clients to download releases.",
            )];
        }
        probes
            .iter()
            .filter_map(|p| match &p.answer {
                Err(error) => Some(HealthIssue::new(
                    Level::Error,
                    format!("Unable to communicate with {}. {error}", p.name),
                )),
                Ok(_) => None,
            })
            .collect()
    }

    /// The answers are those of all the checks here, so one of them forgets for all.
    fn forget(&self) {
        self.0.forget_probe();
    }
}

/// Clients that keep failing and are left alone for a while.
#[derive(Debug)]
pub struct DownloadClientStatusCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for DownloadClientStatusCheck {
    fn name(&self) -> &'static str {
        "DownloadClientStatusCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(clients) = self.0.stored_clients().await else {
            return Vec::new();
        };
        let enabled: Vec<_> = clients.iter().filter(|c| c.row.enable).collect();
        let now = mediarr_db::now();
        let failing: Vec<&str> =
            enabled.iter().filter(|c| c.blocked(now)).map(|c| c.row.name.as_str()).collect();
        if failing.is_empty() {
            return Vec::new();
        }
        if failing.len() == enabled.len() {
            return vec![HealthIssue::new(
                Level::Error,
                "All download clients are unavailable due to failures",
            )];
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!("Download clients are unavailable due to failures: {}", failing.join(", ")),
        )]
    }
}

/// A client removes finished downloads by itself, possibly before they are imported.
#[derive(Debug)]
pub struct RemovesCompletedDownloadsCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for RemovesCompletedDownloadsCheck {
    fn name(&self) -> &'static str {
        "DownloadClientRemovesCompletedDownloadsCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.0
            .probe()
            .await
            .iter()
            .filter_map(|p| match &p.answer {
                Ok(a) if a.status.removes_completed_downloads => Some(HealthIssue::new(
                    Level::Warning,
                    format!(
                        "Download client {} is set to remove completed downloads. This can result in downloads being removed from the client before Mediarr can import them.",
                        p.name
                    ),
                )),
                _ => None,
            })
            .collect()
    }
}

/// A client downloads into a root folder of the library.
#[derive(Debug)]
pub struct RootFolderCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for RootFolderCheck {
    fn name(&self) -> &'static str {
        "DownloadClientRootFolderCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(roots) = self.0.inner.root_folders.list(None).await else {
            return Vec::new();
        };
        let mut issues = Vec::new();
        for probe in self.0.probe().await {
            let Ok(answer) = &probe.answer else { continue };
            for folder in &answer.status.output_root_folders {
                if let Some(root) = roots.iter().find(|r| paths::same(&r.path, folder)) {
                    issues.push(HealthIssue::new(
                        Level::Warning,
                        format!(
                            "Download client {} places downloads in the root folder {}. You should not download to a root folder.",
                            probe.name, root.path
                        ),
                    ));
                }
            }
        }
        issues
    }
}

/// A client sorts finished downloads into folders of its own.
#[derive(Debug)]
pub struct SortingCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for SortingCheck {
    fn name(&self) -> &'static str {
        "DownloadClientSortingCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.0
            .probe()
            .await
            .iter()
            .filter_map(|p| match &p.answer {
                Ok(a) => a.status.sorting_mode.as_ref().map(|mode| {
                    HealthIssue::new(
                        Level::Warning,
                        format!(
                            "Download client {} has {mode} sorting enabled for Mediarr's category. You should disable sorting in your download client to avoid import issues.",
                            p.name
                        ),
                    )
                }),
                Err(_) => None,
            })
            .collect()
    }
}

/// A category Mediarr files downloads under does not exist in the client.
#[derive(Debug)]
pub struct CategoryCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for CategoryCheck {
    fn name(&self) -> &'static str {
        "DownloadClientCategoryCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let mut issues = Vec::new();
        for probe in self.0.probe().await {
            let Ok(answer) = &probe.answer else { continue };
            let Some(categories) = &answer.categories else { continue };
            let mut missing: Vec<&str> = answer
                .configured
                .iter()
                .map(|(_, c)| c.as_str())
                .filter(|c| !c.is_empty() && !categories.iter().any(|have| have.eq_ignore_ascii_case(c)))
                .collect();
            missing.sort_unstable();
            missing.dedup();
            if !missing.is_empty() {
                issues.push(HealthIssue::new(
                    Level::Warning,
                    format!(
                        "Download client {} has no category {}. Downloads sent there are not filed where Mediarr looks for them; add the category in the client or change the settings.",
                        probe.name,
                        missing.join(", ")
                    ),
                ));
            }
        }
        issues
    }
}

/// Imported downloads their client would not give up. They have left the queue, so this is the
/// only page that says it.
#[derive(Debug)]
pub struct RemovalCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for RemovalCheck {
    fn name(&self) -> &'static str {
        "DownloadClientRemovalCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let mut clients: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for (client, download, why) in self.0.not_removed().await {
            clients.entry(client).or_default().push((download, why));
        }
        clients
            .into_iter()
            .map(|(client, stuck)| {
                let (download, why) = &stuck[0];
                let message = format!(
                    "Imported downloads that {client} did not let Mediarr remove: {}, for example {download}: {why}. It is tried again at every check.",
                    stuck.len()
                );
                HealthIssue::new(Level::Warning, message)
            })
            .collect()
    }
}

/// Completed download handling is off: nothing is imported by itself.
#[derive(Debug)]
pub struct ImportMechanismCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for ImportMechanismCheck {
    fn name(&self) -> &'static str {
        "ImportMechanismCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        if self.0.handling().enable_completed_download_handling {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Warning,
            "Enable Completed Download Handling if possible: finished downloads are not imported until it is on.",
        )]
    }
}

/// Download folders a client names that are not paths here, or do not exist.
#[derive(Debug)]
pub struct RemotePathMappingCheck(pub Downloads);

#[async_trait::async_trait]
impl HealthCheck for RemotePathMappingCheck {
    fn name(&self) -> &'static str {
        "RemotePathMappingCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let mut issues = Vec::new();
        for probe in self.0.probe().await {
            let Ok(answer) = &probe.answer else { continue };
            let local = answer.status.is_localhost;
            for folder in &answer.status.output_root_folders {
                if !paths::is_local(folder) {
                    let message = if local {
                        format!(
                            "Local download client {} places downloads in {folder} but this is not a valid path here. Review your download client settings.",
                            probe.name
                        )
                    } else {
                        format!(
                            "Remote download client {} places downloads in {folder} but this is not a valid path here. Review your remote path mappings for {} and the download client settings.",
                            probe.name, probe.host
                        )
                    };
                    issues.push(HealthIssue::new(Level::Error, message));
                    continue;
                }
                if !self.0.inner.fs.exists(std::path::Path::new(folder)).await {
                    let message = if local {
                        format!(
                            "Download client {} places downloads in {folder} but this folder does not appear to exist. Likely a missing or wrong remote path mapping, or the folder is not readable by the user Mediarr runs as.",
                            probe.name
                        )
                    } else {
                        format!(
                            "Remote download client {} places downloads in {folder} but this folder does not appear to exist. Likely a missing or wrong remote path mapping for {}.",
                            probe.name, probe.host
                        )
                    };
                    issues.push(HealthIssue::new(Level::Error, message));
                }
            }
        }
        for (_, problems) in self.0.path_problems().await {
            for problem in problems.into_iter().take(3) {
                issues.push(HealthIssue::new(Level::Error, problem));
            }
        }
        issues.sort_by(|a, b| a.message.cmp(&b.message));
        issues.dedup_by(|a, b| a.message == b.message);
        issues
    }
}

/// Every check, for registration.
pub fn all(downloads: &Downloads) -> Vec<Arc<dyn HealthCheck>> {
    vec![
        Arc::new(DownloadClientCheck(downloads.clone())),
        Arc::new(DownloadClientStatusCheck(downloads.clone())),
        Arc::new(RemovesCompletedDownloadsCheck(downloads.clone())),
        Arc::new(RootFolderCheck(downloads.clone())),
        Arc::new(RemovalCheck(downloads.clone())),
        Arc::new(SortingCheck(downloads.clone())),
        Arc::new(CategoryCheck(downloads.clone())),
        Arc::new(ImportMechanismCheck(downloads.clone())),
        Arc::new(RemotePathMappingCheck(downloads.clone())),
    ]
}
