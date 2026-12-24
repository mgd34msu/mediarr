//! Metadata files: the files media players read beside a title's media files, and the
//! writers that make them (Kodi and Emby's `.nfo`, Emby's legacy `movie.xml`, Roksbox, WDTV and
//! Plex's `.plexmatch`).
//!
//! - [`consumers`] are the writers: what each is set to, which files it names, what goes in them
//! - [`fields`] describes each writer's settings, from which the interface builds its form
//! - [`service::MetadataFiles`] holds the stored writers and keeps the files up to date as
//!   media files are imported, renamed and removed and as titles are refreshed
//! - [`recognise`] tells files that are already on disk to be a writer's, for the import
//!
//! A media type says which kind of files its titles can have with a [`MetadataFilesUse`] in
//! its declarations; a writer is offered and run for the media types whose kind it supports
//! and for no other. The service is put into the core under its type ([`MetadataFiles`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use mediarr_core::Extension;
use mediarr_core::files::{ExtraKind, NewExtraFile, relative_to};
use mediarr_db::sea_orm_migration::MigrationTrait;
use serde::Serialize;
use utoipa::ToSchema;

pub mod consumers;
pub mod entity;
pub mod facts;
pub mod fields;
pub mod migrations;
pub mod recognise;
pub mod service;
pub mod xml;

pub use service::MetadataFiles;

/// What a title is, as far as the files that describe it go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataFilesKind)]
pub enum MetadataKind {
    Movie,
    Series,
    Music,
}

/// A media type's use of the metadata writers: the kind of its titles. A media type puts one
/// into its declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetadataFilesUse {
    pub kind: MetadataKind,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MetafilesExtension;

/// The metadata writers, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MetafilesExtension)
}

#[async_trait::async_trait]
impl Extension for MetafilesExtension {
    fn name(&self) -> &'static str {
        "metafiles"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        let kinds: HashMap<String, MetadataKind> = core
            .media_types()
            .modules()
            .filter_map(|module| {
                module.declarations().get::<MetadataFilesUse>().map(|u| (module.descriptor().id, u.kind))
            })
            .collect();
        let service = MetadataFiles::new(
            core.db().clone(),
            core.fs().clone(),
            core.files().clone(),
            core.library().clone(),
            core.tags().clone(),
            core.events().clone(),
            core.service::<mediarr_metadata::Gateway>(),
            kinds,
        );
        service.follow(core.events().subscribe());
        core.provide(Arc::new(service));
        Ok(())
    }
}

impl MetadataFiles {
    /// Whether `path`, a file below the folder of a version, is one of the files a writer
    /// makes, and the record of it as such: what the import pipeline records for a metadata
    /// file it finds beside the media files it imports (upstream's `ExistingMetadataImporter`).
    /// Subtitles and files of no writer give `None`, and so does one of a single media file when
    /// that one is not there: without it, its record would be taken for left behind. There is no
    /// hash in the record, which says that the file was found and is not to be deleted as one
    /// that a writer wrote.
    pub async fn recognise(
        core: &mediarr_core::Core,
        title_id: i64,
        version_id: i64,
        path: &Path,
    ) -> Option<NewExtraFile> {
        let service = core.service::<MetadataFiles>()?;
        let (title, version) = core.library().version(version_id).await.ok()?;
        if title.id != title_id {
            return None;
        }
        let kind = service.kind_of(&title.media_type)?;
        let relative = relative_to(&version.path, path)?;
        let extension =
            path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if recognise::SUBTITLE_EXTENSIONS.contains(&extension.as_str()) {
            return None;
        }
        let media = core.files().of_version(version_id).await.ok()?;
        let stem_of = |name: &str| {
            Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        };
        let siblings: Vec<String> = media.iter().map(|m| stem_of(&m.relative_path)).collect();
        let parent_name = path
            .parent()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_nfo = if extension == "nfo" {
            let small = core.fs().metadata(path).await.is_ok_and(|m| m.len() <= recognise::LARGEST_NFO);
            small && core.fs().read_to_string(path).await.is_ok_and(|text| recognise::is_xbmc_nfo(&text))
        } else {
            false
        };
        let stem = stem_of(&relative);
        for consumer in consumers::Consumer::ALL {
            if !consumer.kinds().contains(&kind)
                || !consumers::recognises(consumer, &relative, &parent_name, &siblings, is_nfo)
            {
                continue;
            }
            let of_folder = stem.eq_ignore_ascii_case("movie");
            let own = stem.strip_suffix("-thumb").unwrap_or(&stem);
            let named_for = media.iter().find(|m| stem_of(&m.relative_path).eq_ignore_ascii_case(own));
            let media_file_id = match (named_for, consumers::role_of(&relative), media.as_slice()) {
                (Some(video), ..) => Some(video.id),
                (None, consumers::FileRole::PerMediaFile, [only]) if of_folder => Some(only.id),
                (None, consumers::FileRole::PerMediaFile, _) => return None,
                (None, consumers::FileRole::PerVersion, _) => None,
            };
            return Some(NewExtraFile {
                title_id,
                version_id,
                media_file_id,
                kind: ExtraKind::Metadata,
                consumer: Some(consumer.implementation().to_string()),
                relative_path: relative,
                language: None,
                language_tags: Vec::new(),
                hash: None,
            });
        }
        None
    }
}
