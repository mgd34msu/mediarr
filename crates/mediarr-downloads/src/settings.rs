//! Settings of download handling as a whole, kept in the core's settings under
//! `downloadHandling`.

use mediarr_core::settings::Section;

/// How finished and failed downloads are handled.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DownloadHandling {
    /// Import finished downloads from the clients by themselves. Off, they wait for a person.
    pub enable_completed_download_handling: bool,
    /// When a download fails, search for another release of the same thing.
    pub auto_redownload_failed: bool,
    /// Also when the failed release was picked by a person from search results.
    pub auto_redownload_failed_from_interactive_search: bool,
    /// Not read: whether torrents are hard linked into the library is said once, by
    /// `copyUsingHardlinks` of the media management settings. The field stays so that settings
    /// stored with it, and requests that send it, are still taken.
    pub use_hardlinks: bool,
    /// Names of folders that blackhole clients and others leave while they are still working
    /// on a download (unpacking, verifying). Downloads in such a folder are not imported yet.
    pub download_client_working_folders: String,
    /// How many entries of a client's history are read.
    pub download_client_history_limit: u32,
}

impl Default for DownloadHandling {
    fn default() -> Self {
        Self {
            enable_completed_download_handling: true,
            auto_redownload_failed: true,
            auto_redownload_failed_from_interactive_search: true,
            use_hardlinks: true,
            download_client_working_folders: "_UNPACK_|_FAILED_".into(),
            download_client_history_limit: 60,
        }
    }
}

impl Section for DownloadHandling {
    const KEY: &'static str = "downloadHandling";

    fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=1000).contains(&self.download_client_history_limit) {
            return Err("the history limit is 1 to 1000 entries".into());
        }
        if self.download_client_working_folders.contains(['/', '\\']) {
            return Err("working folders are names, separated by |, without slashes".into());
        }
        Ok(())
    }
}

impl DownloadHandling {
    /// The working folder names, each once.
    pub fn working_folders(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .download_client_working_folders
            .split('|')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        out.dedup();
        out
    }
}
