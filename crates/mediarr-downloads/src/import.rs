//! Importing a finished download into the library.
//!
//! What a download is imported as is a matter for its media type: the movie pipeline names
//! and records movie files, the TV pipeline splits season packs into episodes. A media type
//! that has an import of its own hands it to the download service ([`Importer`],
//! [`crate::Downloads::set_importer`]). Every other media type gets [`FolderImporter`]: the
//! media files of the download are put into the folder of the version the release was
//! grabbed for, keeping the layout they had below the download's own folder. Torrents are
//! hard linked where they can be (so that they keep seeding without taking space twice) when
//! the media management settings say so, and copied otherwise; usenet downloads, which
//! nothing needs any more, are moved.
//!
//! Every change goes through the filesystem gate: in safe mode nothing is imported, and the
//! download waits in the queue with the reason.

use std::path::{Path, PathBuf};

use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::settings::SettingsStore;
use mediarr_db::Db;
use mediarr_db::sea_orm::EntityTrait;
use mediarr_fs::Fs;

use crate::model::{Protocol, Release};
use crate::paths;

/// What an import is asked to do.
#[derive(Debug, Clone)]
pub struct ImportJob {
    pub grab_id: i64,
    pub media_type: Option<String>,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub release: Release,
    pub protocol: Protocol,
    /// The finished download, as a path on this machine.
    pub output_path: String,
    /// The client is done with the files: they may be moved.
    pub can_move_files: bool,
    pub client_name: String,
    pub download_id: String,
}

/// What became of one file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFile {
    /// The file in the download.
    pub path: String,
    /// Where it is in the library, when it was imported.
    #[schema(required = true)]
    pub destination: Option<String>,
    pub imported: bool,
    /// Why it was not.
    pub errors: Vec<String>,
}

/// What became of an import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    pub files: Vec<ImportedFile>,
    /// Everything of the grab is already in the library, from an earlier import.
    pub already_imported: bool,
}

impl ImportOutcome {
    pub fn imported_any(&self) -> bool {
        self.files.iter().any(|f| f.imported)
    }

    pub fn complete(&self) -> bool {
        self.already_imported || (!self.files.is_empty() && self.files.iter().all(|f| f.imported))
    }
}

/// What a download is of in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub title_id: i64,
    /// The version that is to get it.
    pub version_id: i64,
    /// The items it holds: episodes, tracks.
    pub item_ids: Vec<i64>,
}

/// The import of one media type.
#[async_trait::async_trait]
pub trait Importer: Send + Sync + 'static {
    async fn import(&self, job: &ImportJob) -> ImportOutcome;

    /// What a finished download that was not grabbed here is, going by the name its client
    /// shows and what lies at `output_path`; the reason when that cannot be said for certain,
    /// for example when two versions of a title could take it. `None` from an importer that
    /// does not tell, so that such a download waits for a person.
    async fn identify(
        &self,
        _media_type: &str,
        _name: &str,
        _output_path: &str,
    ) -> Option<std::result::Result<Identified, String>> {
        None
    }
}

/// Extensions of the files that are imported: video, audio, and the subtitles beside them.
const MEDIA_EXTENSIONS: &[&str] = &[
    // video
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "mpg", "mpeg", "m2ts", "ts", "vob", "webm", "flv", "ogv",
    "divx", "xvid", "3gp", "iso", "img", "rmvb", "strm", // audio
    "flac", "mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "wv", "ape", "alac", "aiff", "aif",
    "dsf", "dff", "wma", "mka", // subtitles
    "srt", "ass", "ssa", "sub", "idx", "sup", "vtt",
];

fn wanted(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| MEDIA_EXTENSIONS.iter().any(|m| m.eq_ignore_ascii_case(ext)))
}

/// Sample files that come with releases; skipped when there is anything else.
fn is_sample(path: &Path) -> bool {
    let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    name == "sample"
        || name.starts_with("sample-")
        || name.ends_with("-sample")
        || name.ends_with(".sample")
        || name.contains(".sample.")
        || path.components().any(|c| {
            c.as_os_str().eq_ignore_ascii_case("sample") || c.as_os_str().eq_ignore_ascii_case("samples")
        })
}

/// The default import: media files into the version's folder.
#[derive(Debug, Clone)]
pub struct FolderImporter {
    db: Db,
    fs: Fs,
    settings: SettingsStore,
}

impl FolderImporter {
    pub fn new(db: Db, fs: Fs, settings: SettingsStore) -> Self {
        Self { db, fs, settings }
    }

    /// The one setting for hard links, which the imports of every media type follow.
    fn use_hardlinks(&self) -> bool {
        self.settings.get::<MediaManagementSettings>().copy_using_hardlinks
    }

    /// Every file below `root` (or `root` itself), with its path below `root`.
    async fn files(&self, root: &Path) -> std::io::Result<Vec<(PathBuf, PathBuf)>> {
        let meta = self.fs.metadata(root).await.map_err(std::io::Error::other)?;
        if meta.is_file() {
            let name = root.file_name().map(PathBuf::from).unwrap_or_default();
            return Ok(vec![(root.to_path_buf(), name)]);
        }
        let found = self.fs.files_below(root, |_| true).await.map_err(std::io::Error::other)?;
        let (mut out, mut own) = (Vec::new(), Vec::new());
        for path in found.files {
            let relative = path.strip_prefix(root).map(Path::to_path_buf).unwrap_or_default();
            let list = if self.is_link(&path).await { &mut out } else { &mut own };
            list.push((path, relative));
        }
        // Links come first: the file one leads to is gone from the download once it was moved.
        out.append(&mut own);
        Ok(out)
    }

    async fn is_link(&self, path: &Path) -> bool {
        self.fs.symlink_metadata(path).await.is_ok_and(|meta| meta.is_symlink())
    }

    /// Brings one file of the download at `root` into the library.
    async fn transfer(&self, from: &Path, to: &Path, root: &Path, job: &ImportJob) -> Result<(), String> {
        let folder = to.parent().unwrap_or(to);
        self.fs.create_dir_all(folder).await.map_err(|e| e.to_string())?;
        // A client says when it is done with the files, which for a torrent is when it is done
        // seeding.
        let mut stays = !job.can_move_files;
        let is_link = self.is_link(from).await;
        let download = if from == root { root.parent().unwrap_or(root) } else { root };
        let real = self.fs.real_path(from).await;
        let inside = real.starts_with(self.fs.real_path(download).await);
        if is_link && !inside {
            // The download only says where the file is, so the library gets the same link.
            self.fs.copy_link(from, to, download, folder).await.map_err(|e| e.to_string())?;
            if !stays {
                self.fs.remove_file(from).await.map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        // What lies elsewhere is not the download's to give away, which is everything when the
        // download is itself a link to a folder. A file with a link to it in the download is
        // imported under its own name as well.
        stays |= is_link || !inside || (from != root && self.is_link(root).await);
        let from = if is_link { real.as_path() } else { from };
        if stays {
            if job.protocol == Protocol::Torrent && self.use_hardlinks() {
                match self.fs.hard_link(from, to).await {
                    Ok(()) => return Ok(()),
                    Err(error) if error.is_safe_mode() => return Err(error.to_string()),
                    Err(error) => {
                        tracing::debug!(%error, "a hard link could not be made; the file is copied")
                    }
                }
            }
            return self.fs.copy(from, to).await.map(|_| ()).map_err(|e| e.to_string());
        }
        match self.fs.rename(from, to).await {
            Ok(()) => Ok(()),
            Err(error) if error.io_kind() == Some(std::io::ErrorKind::CrossesDevices) => {
                // Another file system: copy, then take the original away.
                self.fs.copy(from, to).await.map_err(|e| e.to_string())?;
                let Err(error) = self.fs.remove_file(from).await else { return Ok(()) };
                // The file must not end up in both places: the copy is taken back.
                if let Err(second) = self.fs.remove_file(to).await {
                    tracing::warn!(error = %second, path = %to.display(), "a copy could not be taken back");
                }
                Err(error.to_string())
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

#[async_trait::async_trait]
impl Importer for FolderImporter {
    async fn import(&self, job: &ImportJob) -> ImportOutcome {
        let fail = |message: String| ImportOutcome {
            files: vec![ImportedFile {
                path: job.output_path.clone(),
                destination: None,
                imported: false,
                errors: vec![message],
            }],
            already_imported: false,
        };
        let Some(version_id) = job.version_id else {
            return fail(
                "The release was not grabbed for a version of a title, so there is nowhere to import it"
                    .into(),
            );
        };
        let version = match mediarr_core::entity::title_version::Entity::find_by_id(version_id)
            .one(self.db.conn())
            .await
        {
            Ok(Some(version)) => version,
            Ok(None) => return fail(format!("Version {version_id} is no longer in the library")),
            Err(error) => return fail(format!("The version could not be read: {error}")),
        };
        let root = PathBuf::from(&job.output_path);
        let found = match self.files(&root).await {
            Ok(found) => found,
            Err(error) => return fail(format!("{} could not be read: {error}", job.output_path)),
        };
        let media: Vec<_> = found.into_iter().filter(|(path, _)| wanted(path)).collect();
        let main: Vec<_> = if media.iter().any(|(p, _)| !is_sample(p)) {
            media.into_iter().filter(|(p, _)| !is_sample(p)).collect()
        } else {
            media
        };
        let destination_root = PathBuf::from(&version.path);
        let mut files = Vec::new();
        for (path, relative) in main {
            let destination = destination_root.join(&relative);
            let shown = path.display().to_string();
            // A file that is already there with the same size was imported before.
            if let (Ok(have), Ok(new)) = (self.fs.metadata(&destination).await, self.fs.metadata(&path).await)
                && have.len() == new.len()
            {
                files.push(ImportedFile {
                    path: shown,
                    destination: Some(destination.display().to_string()),
                    imported: true,
                    errors: Vec::new(),
                });
                continue;
            }
            if self.fs.exists(&destination).await {
                files.push(ImportedFile {
                    path: shown,
                    destination: None,
                    imported: false,
                    errors: vec![format!("{} already exists and is a different file", destination.display())],
                });
                continue;
            }
            match self.transfer(&path, &destination, &root, job).await {
                Ok(()) => files.push(ImportedFile {
                    path: shown,
                    destination: Some(destination.display().to_string()),
                    imported: true,
                    errors: Vec::new(),
                }),
                Err(error) => files.push(ImportedFile {
                    path: shown,
                    destination: None,
                    imported: false,
                    errors: vec![error],
                }),
            }
        }
        if !files.is_empty() {
            tracing::info!(
                download = %job.release.title,
                version = %paths::clean(&version.path),
                imported = files.iter().filter(|f| f.imported).count(),
                of = files.len(),
                "imported a finished download"
            );
        }
        ImportOutcome { files, already_imported: false }
    }
}
