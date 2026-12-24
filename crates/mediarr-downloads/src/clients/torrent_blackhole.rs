//! The torrent blackhole: torrent files (and, when asked, magnet links) are saved into a
//! folder another program watches, and finished downloads are picked up from a watch folder.
//!
//! Behaviour follows upstream `Download/Clients/Blackhole/TorrentBlackhole`. A download is
//! known by its name: the torrent's own name, which is what the downloader calls the folder
//! or file it makes, so the download in the watch folder is matched to its grab. Files are
//! written only through the filesystem gate.

use std::sync::Arc;

use mediarr_http::ReadAllowlist;
use serde::Deserialize;
use serde_json::Value;

use super::folder::{self, WatchFolder};
use super::{ClientKind, Context, DownloadClient, no_host};
use crate::error::{Error, Result};
use crate::fields::{self, Field, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, Payload, Protocol, TestFailure};
use crate::{paths, torrent};

pub fn kind() -> ClientKind {
    ClientKind {
        id: "torrentBlackhole",
        name: "Torrent Blackhole",
        protocol: Protocol::Torrent,
        description: "Saves torrent files into a folder another program watches, and imports what appears in a watch folder.",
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
    ReadAllowlist::builder("torrentBlackhole").build()
}

fn settings_fields(_scopes: &[Scope]) -> Vec<Field> {
    vec![
        Field::path(
            "torrentFolder",
            "Torrent folder",
            "The folder the .torrent files are saved in, for the torrent client to pick up.",
        )
        .required(),
        Field::path(
            "watchFolder",
            "Watch folder",
            "The folder finished downloads appear in. Mediarr imports from here; it should only hold finished downloads.",
        )
        .required(),
        Field::checkbox(
            "saveMagnetFiles",
            "Save magnet files",
            "Save magnet links into the torrent folder when there is no torrent file, with the extension below.",
            false,
        ),
        Field::text(
            "magnetFileExtension",
            "Magnet file extension",
            "The extension magnet links are saved with, such as .magnet.",
            ".magnet",
        )
        .required(),
        Field::checkbox(
            "readOnly",
            "Read only",
            "Copy or hard link finished downloads instead of moving them, so the torrent client can keep seeding.",
            true,
        ),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    torrent_folder: String,
    watch_folder: String,
    save_magnet_files: bool,
    magnet_file_extension: String,
    read_only: bool,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for (folder, what) in
        [(&settings.torrent_folder, "torrent folder"), (&settings.watch_folder, "watch folder")]
    {
        if !paths::is_local(folder.trim()) {
            return Err(Error::invalid(format!("the {what} must be a full path on this machine")));
        }
    }
    if settings.magnet_file_extension.trim().trim_matches('.').is_empty() {
        return Err(Error::invalid("the magnet file extension must not be empty"));
    }
    Ok(Arc::new(TorrentBlackhole { context, settings, watch: WatchFolder::default() }))
}

struct TorrentBlackhole {
    context: Context,
    settings: Settings,
    watch: WatchFolder,
}

#[async_trait::async_trait]
impl DownloadClient for TorrentBlackhole {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let title = paths::clean_file_name(&request.release.title);
        match &request.payload {
            Payload::TorrentFile { bytes, .. } => {
                let name = format!("{title}.torrent");
                folder::write(
                    &self.context,
                    &self.settings.torrent_folder,
                    &name,
                    bytes,
                    "saving a torrent file",
                )
                .await?;
                let content = torrent::name(bytes).unwrap_or_else(|| request.release.title.clone());
                Ok(folder::download_id(&content))
            }
            Payload::Magnet { uri, .. } => {
                if !self.settings.save_magnet_files {
                    return Err(Error::Unsupported(
                        "the torrent blackhole is not set to save magnet links".into(),
                    ));
                }
                let extension = self.settings.magnet_file_extension.trim().trim_start_matches('.');
                let name = format!("{title}.{extension}");
                folder::write(
                    &self.context,
                    &self.settings.torrent_folder,
                    &name,
                    uri.as_bytes(),
                    "saving a magnet link",
                )
                .await?;
                let content = torrent::magnet(uri)
                    .ok()
                    .and_then(|m| m.name)
                    .unwrap_or_else(|| request.release.title.clone());
                Ok(folder::download_id(&content))
            }
            Payload::Nzb { .. } => {
                Err(Error::Unsupported("the torrent blackhole takes torrents only".into()))
            }
        }
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut items = self.watch.scan(&self.context, &self.settings.watch_folder).await?;
        for item in &mut items {
            item.can_move_files = !self.settings.read_only;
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
        // The folder for the torrents can lie in the watch folder and look like a download there.
        let shared =
            [&self.settings.watch_folder, &self.settings.torrent_folder].map(|folder| paths::clean(folder));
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
            folder::test_folder(&self.context, &self.settings.torrent_folder, "torrentFolder", true).await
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

    fn prefers_torrent_file(&self) -> bool {
        true
    }
}
