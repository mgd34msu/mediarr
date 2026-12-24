//! Pneumatic: NZBs for the Kodi add-on of that name. The NZB is saved into a folder Kodi can
//! reach, with a `.strm` file beside the library that tells the add-on to fetch it.
//!
//! Behaviour follows upstream `Download/Clients/Pneumatic`. The `.strm` files are the
//! downloads: each is finished as soon as it is written, and is what is imported. A download
//! is known by its `.strm` file name. Files are written only through the filesystem gate.

use std::path::Path;
use std::sync::Arc;

use mediarr_http::ReadAllowlist;
use serde::Deserialize;
use serde_json::Value;

use super::folder;
use super::{ClientKind, Context, DownloadClient, no_host};
use crate::error::{Error, Result};
use crate::fields::{self, Field, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "pneumatic",
        name: "Pneumatic",
        protocol: Protocol::Usenet,
        description: "Hands NZBs to the Pneumatic add-on of Kodi through .strm files.",
        info_url: "https://github.com/kodi-pneumatic/plugin.program.pneumatic",
        fields: settings_fields,
        allowlist,
        service_url: super::no_service,
        host: no_host,
        build,
    }
}

/// Nothing is sent over the network.
fn allowlist() -> ReadAllowlist {
    ReadAllowlist::builder("pneumatic").build()
}

fn settings_fields(_scopes: &[Scope]) -> Vec<Field> {
    vec![
        Field::path(
            "nzbFolder",
            "NZB folder",
            "The folder the NZBs are saved in. Kodi must be able to reach it under the same path.",
        )
        .required(),
        Field::path(
            "strmFolder",
            "Strm folder",
            "The folder the .strm files are written to; Mediarr imports them from here.",
        )
        .required(),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    nzb_folder: String,
    strm_folder: String,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for (folder, what) in [(&settings.nzb_folder, "NZB folder"), (&settings.strm_folder, "strm folder")] {
        if !paths::is_local(folder.trim()) {
            return Err(Error::invalid(format!("the {what} must be a full path on this machine")));
        }
    }
    Ok(Arc::new(Pneumatic { context, settings }))
}

struct Pneumatic {
    context: Context,
    settings: Settings,
}

#[async_trait::async_trait]
impl DownloadClient for Pneumatic {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let Payload::Nzb { bytes, .. } = &request.payload else {
            return Err(Error::Unsupported("Pneumatic takes NZBs only".into()));
        };
        // One .strm file stands for the download, and no import can split it into episodes.
        if request.release.season_pack {
            return Err(Error::ReleaseRejected("Pneumatic cannot take a release of a whole season".into()));
        }
        let title = paths::clean_file_name(&request.release.title);
        let nzb = folder::write(
            &self.context,
            &self.settings.nzb_folder,
            &format!("{title}.nzb"),
            bytes,
            "saving an NZB",
        )
        .await?;
        let contents = format!(
            "plugin://plugin.program.pneumatic/?mode=strm&type=add_file&nzb={}&nzbname={title}",
            nzb.display()
        );
        let strm_name = format!("{title}.strm");
        folder::write(
            &self.context,
            &self.settings.strm_folder,
            &strm_name,
            contents.as_bytes(),
            "writing a .strm file",
        )
        .await?;
        Ok(folder::download_id(&strm_name))
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let folder = self.settings.strm_folder.trim();
        let fs = &self.context.fs;
        let mut out = Vec::new();
        for entry in fs.read_dir(Path::new(folder)).await? {
            if !entry.is_file {
                continue;
            }
            let name = entry.file_name.to_string_lossy().into_owned();
            if !Path::new(&name).extension().is_some_and(|e| e == "strm") {
                continue;
            }
            let mut item = ClientItem::new(
                folder::download_id(&name),
                paths::clean_file_name(&name),
                ItemStatus::Completed,
            );
            item.total_size = fs.metadata(&entry.path).await.map(|m| m.len() as i64).unwrap_or(0);
            item.remaining_time = Some(0);
            item.output_path = Some(entry.path.display().to_string());
            item.can_move_files = true;
            // Nothing is removed from Pneumatic: the .strm file is what is imported.
            item.can_be_removed = false;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, _item: &ClientItem, _delete_data: bool) -> Result<()> {
        Err(Error::Unsupported("Pneumatic downloads cannot be removed; delete the .strm file instead".into()))
    }

    async fn status(&self) -> Result<ClientStatus> {
        Ok(ClientStatus { is_localhost: true, ..Default::default() })
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        if let Some(failure) =
            folder::test_folder(&self.context, &self.settings.nzb_folder, "nzbFolder", true).await
        {
            failures.push(failure);
        }
        if let Some(failure) =
            folder::test_folder(&self.context, &self.settings.strm_folder, "strmFolder", true).await
        {
            failures.push(failure);
        }
        failures
    }
}
