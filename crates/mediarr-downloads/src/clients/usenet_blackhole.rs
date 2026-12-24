//! The usenet blackhole: NZB files are saved into a folder another program watches, and
//! finished downloads are picked up from a watch folder.
//!
//! Behaviour follows upstream `Download/Clients/Blackhole/UsenetBlackhole`. A download is
//! known by its name, the release title the NZB was saved as, which is what usenet
//! downloaders call the folder they unpack it into. Files are written only through the
//! filesystem gate.

use std::sync::Arc;

use mediarr_http::ReadAllowlist;
use serde::Deserialize;
use serde_json::Value;

use super::folder::{self, WatchFolder};
use super::{ClientKind, Context, DownloadClient, no_host};
use crate::error::{Error, Result};
use crate::fields::{self, Field, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "usenetBlackhole",
        name: "Usenet Blackhole",
        protocol: Protocol::Usenet,
        description: "Saves NZB files into a folder another program watches, and imports what appears in a watch folder.",
        info_url: "",
        fields: settings_fields,
        allowlist,
        service_url: super::no_service,
        host: no_host,
        build,
    }
}

/// Nothing is sent over the network.
fn allowlist() -> ReadAllowlist {
    ReadAllowlist::builder("usenetBlackhole").build()
}

fn settings_fields(_scopes: &[Scope]) -> Vec<Field> {
    vec![
        Field::path("nzbFolder", "NZB folder", "The folder the .nzb files are saved in, for the usenet client to pick up.")
            .required(),
        Field::path(
            "watchFolder",
            "Watch folder",
            "The folder finished downloads appear in. Mediarr imports from here; it should only hold finished downloads.",
        )
        .required(),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    nzb_folder: String,
    watch_folder: String,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for (folder, what) in [(&settings.nzb_folder, "NZB folder"), (&settings.watch_folder, "watch folder")] {
        if !paths::is_local(folder.trim()) {
            return Err(Error::invalid(format!("the {what} must be a full path on this machine")));
        }
    }
    Ok(Arc::new(UsenetBlackhole { context, settings, watch: WatchFolder::default() }))
}

struct UsenetBlackhole {
    context: Context,
    settings: Settings,
    watch: WatchFolder,
}

#[async_trait::async_trait]
impl DownloadClient for UsenetBlackhole {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let Payload::Nzb { bytes, .. } = &request.payload else {
            return Err(Error::Unsupported("the usenet blackhole takes NZBs only".into()));
        };
        let title = paths::clean_file_name(&request.release.title);
        let name = format!("{title}.nzb");
        folder::write(&self.context, &self.settings.nzb_folder, &name, bytes, "saving an NZB").await?;
        Ok(folder::download_id(&title))
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut items = self.watch.scan(&self.context, &self.settings.watch_folder).await?;
        for item in &mut items {
            item.can_move_files = true;
            item.can_be_removed = self.context.definition.remove_completed;
        }
        Ok(items)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        if !delete_data {
            return Err(Error::Unsupported(
                "a blackhole cannot remove a download without deleting its files".into(),
            ));
        }
        // The folder for the NZBs can lie in the watch folder and look like a download there.
        let shared =
            [&self.settings.watch_folder, &self.settings.nzb_folder].map(|folder| paths::clean(folder));
        folder::delete_data(&self.context, item, &shared).await
    }

    fn is_ours_alone(&self) -> bool {
        true
    }

    async fn status(&self) -> Result<ClientStatus> {
        Ok(ClientStatus {
            is_localhost: true,
            output_root_folders: vec![paths::clean(self.settings.watch_folder.trim())],
            ..Default::default()
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        if let Some(failure) =
            folder::test_folder(&self.context, &self.settings.nzb_folder, "nzbFolder", true).await
        {
            failures.push(failure);
        }
        if let Some(failure) =
            folder::test_folder(&self.context, &self.settings.watch_folder, "watchFolder", true).await
        {
            failures.push(failure);
        }
        failures
    }
}
