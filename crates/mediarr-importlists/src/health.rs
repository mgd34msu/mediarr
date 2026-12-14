//! Health checks of the import lists (upstream `ImportListStatusCheck`,
//! `ImportListRootFolderCheck`).

use std::collections::BTreeMap;

use mediarr_core::health::{HealthCheck, HealthIssue, Level};

use crate::service::ImportLists;

const TRIGGERS: &[&str] = &["importList", "importListStatus", "rootFolder"];

/// Lists that are left alone after failing.
#[derive(Debug)]
pub struct StatusCheck(pub ImportLists);

#[async_trait::async_trait]
impl HealthCheck for StatusCheck {
    fn name(&self) -> &'static str {
        "ImportListStatusCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(lists) = self.0.stored().await else { return Vec::new() };
        let now = mediarr_db::now();
        let enabled: Vec<_> = lists.iter().filter(|l| l.row.enabled).collect();
        let failing: Vec<&str> =
            enabled.iter().filter(|l| l.blocked(now)).map(|l| l.row.name.as_str()).collect();
        if failing.is_empty() {
            Vec::new()
        } else if failing.len() == enabled.len() {
            vec![HealthIssue::new(Level::Error, "All lists are unavailable due to failures")]
        } else {
            vec![HealthIssue::new(
                Level::Warning,
                format!("Lists unavailable due to failures: {}", failing.join(", ")),
            )]
        }
    }
}

/// Lists whose root folder is gone or cannot be read.
#[derive(Debug)]
pub struct RootFolderCheck(pub ImportLists);

#[async_trait::async_trait]
impl HealthCheck for RootFolderCheck {
    fn name(&self) -> &'static str {
        "ImportListRootFolderCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(lists) = self.0.stored().await else { return Vec::new() };
        let Ok(folders) = self.0.inner.root_folders.list(None).await else { return Vec::new() };
        // Path to the lists that use it.
        let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for list in lists.iter().filter(|l| l.row.enabled) {
            let Some(id) = list.row.root_folder_id else { continue };
            match folders.iter().find(|f| f.id == id) {
                Some(folder) if folder.accessible => {}
                Some(folder) => missing.entry(folder.path.clone()).or_default().push(list.row.name.clone()),
                None => missing.entry(format!("root folder {id}")).or_default().push(list.row.name.clone()),
            }
        }
        if missing.is_empty() {
            return Vec::new();
        }
        let info: Vec<String> =
            missing.iter().map(|(path, names)| format!("{path} ({})", names.join(", "))).collect();
        let message = if info.len() == 1 {
            format!("Missing root folder for import list(s): {}", info[0])
        } else {
            format!("Multiple root folders are missing for import lists: {}", info.join(" | "))
        };
        vec![HealthIssue::new(Level::Error, message)]
    }
}
