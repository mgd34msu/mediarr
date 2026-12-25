//! Music. An artist has albums; an album exists as one or more releases (the original, a
//! reissue, another country's pressing), of which one is the wanted one; a release has tracks.
//!
//! This is upstream's model (reference/lidarr/src/NzbDrone.Core/Music/Model/Release.cs: a
//! release belongs to an album and carries `Monitored`, and tracks belong to a release). A
//! track's number is its position in the whole release, so that it is unique there; the disc
//! it is on and the number printed for it are fields of its data.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

mod asf;
pub mod commands;
pub mod data;
pub mod fingerprint;
pub mod identify;
pub mod import;
pub mod planner;
pub mod profiles;
pub mod retag;
pub mod service;
pub mod settings;
pub mod stats;
pub mod tags;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaTypeDescriptor, SettingField, SettingsSection, SortKey,
};
use mediarr_core::scheduler::TaskDefinition;
use mediarr_core::settings::Section as _;

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "artist";

#[derive(Debug, Default, Clone, Copy)]
pub struct Music;

impl MediaModule for Music {
    /// The metadata gateway serves music from the providers it knows for them, in their usual
    /// order unless the user set another.
    /// Searches for this media type are made in the indexers' Audio categories (3000 and
    /// those below it).
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new()
            .with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Music))
            .with(mediarr_indexers::service::IndexerUse {
                categories: vec![3000],
                setting: "musicCategories",
            })
            .with(mediarr_importlists::ImportListUse { kind: mediarr_importlists::ListKind::Music })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Music))
            .with(mediarr_metafiles::MetadataFilesUse { kind: mediarr_metafiles::MetadataKind::Music })
            .with(mediarr_notifications::NotificationUse {
                label: "Artist",
                env_prefix: "Lidarr",
                env_title: "Artist",
                date_variables: &[],
                plex_section: "artist",
                emby_item: "MusicArtist",
                kodi: Some(mediarr_notifications::KodiLibrary {
                    method: "AudioLibrary.GetArtists",
                    list: "artists",
                    identifier: "musicbrainzartistid",
                    source: "musicbrainz",
                }),
                trakt_list: None,
                notifiarr_app: "lidarr",
                links: &[mediarr_notifications::LinkTemplate {
                    id: "musicbrainz",
                    label: "MusicBrainz",
                    source: "musicbrainz",
                    url: "https://musicbrainz.org/artist/{}",
                }],
                items: Some(mediarr_notifications::ItemNames {
                    list: "albums",
                    env: "Album",
                    parent_env: "Artist",
                    file: "Track",
                    added_event: "ArtistAdd",
                }),
            })
    }

    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "music".into(),
            label: "Music".into(),
            plural: "Music".into(),
            title_label: "Artist".into(),
            title_plural: "Artists".into(),
            icon: "music".into(),
            icon_path: "M9 18V5l11-2v13 M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z \
                        M20 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z"
                .into(),
            item_kinds: vec![
                ItemKind::new("album", "Album", "Albums", false).fields(vec![
                    DataField::new("albumType", "Type", DataKind::Text).in_list(),
                    DataField::new("releaseDate", "Released", DataKind::Date).in_list().sortable(),
                ]),
                // Exactly one release of an album is the monitored one.
                ItemKind::new("release", "Release", "Releases", false).exclusive().fields(vec![
                    DataField::new("country", "Country", DataKind::Text).in_list(),
                    DataField::new("format", "Format", DataKind::Text).in_list(),
                    DataField::new("trackCount", "Tracks", DataKind::Integer).in_list(),
                    DataField::new("releaseDate", "Released", DataKind::Date).sortable(),
                    DataField::new("disambiguation", "Disambiguation", DataKind::Text),
                ]),
                ItemKind::new("track", "Track", "Tracks", true).fields(vec![
                    DataField::new("mediumNumber", "Disc", DataKind::Integer).in_list(),
                    DataField::new("trackNumber", "Number on the disc", DataKind::Text).in_list(),
                    DataField::new("duration", "Duration (seconds)", DataKind::Integer).in_list(),
                ]),
            ],
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("artistType", "Type", DataKind::Text).in_list(),
                DataField::new("disambiguation", "Disambiguation", DataKind::Text),
                DataField::new("status", "Status", DataKind::Text),
            ],
            // What upstream keeps per artist and per instance
            // (reference/lidarr/src/NzbDrone.Core/Music/Model/Artist.cs, `MonitorNewItems`;
            // the choices are NewItemMonitorTypes.cs beside it).
            version_fields: vec![SettingField::one_of(
                "monitorNewItems",
                "New albums",
                "Which albums that appear later are monitored in this version.",
                &[
                    ("all", "All new albums"),
                    ("none", "None"),
                    ("new", "Only albums released after the newest one"),
                ],
                "all",
            )],
            settings: vec![SettingsSection {
                key: settings::MusicSettings::KEY.into(),
                label: "Music".into(),
                fields: vec![
                    SettingField::one_of(
                        "writeAudioTags",
                        "Write audio tags",
                        "When the library's metadata is written into the tags of audio files.",
                        &[
                            ("no", "Never"),
                            ("newFiles", "For new downloads only"),
                            ("allFiles", "For new downloads and retags"),
                            ("sync", "For all files, kept in sync with the metadata"),
                        ],
                        "no",
                    ),
                    SettingField::boolean(
                        "embedCoverArt",
                        "Embed cover art",
                        "Put the album's cover into the audio files when their tags are written.",
                        true,
                    ),
                    SettingField::boolean(
                        "scrubAudioTags",
                        "Scrub existing tags",
                        "Take out tags the library does not write when it writes tags.",
                        false,
                    ),
                    SettingField::one_of(
                        "allowFingerprinting",
                        "Allow fingerprinting",
                        "Fingerprint files with Chromaprint's fpcalc and look them up at AcoustID when their tags leave doubt.",
                        &[("never", "Never"), ("newFiles", "For new imports only"), ("allFiles", "Always")],
                        "newFiles",
                    ),
                    SettingField::text(
                        "fpcalcPath",
                        "fpcalc path",
                        "Where Chromaprint's fpcalc program is; looked for on the PATH when empty.",
                        1000,
                        "",
                    ),
                ],
            }],
            // An artist has no year.
            sort_keys: vec![SortKey::new("name", "Name"), SortKey::new("added", "Added")],
            calendar: vec![mediarr_core::media::CalendarDate::of_item("album", "releaseDate", "Released")],
            api: "artist".into(),
            id_schemes: vec!["musicbrainz".into()],
            // Upstream's `MonitorTypes` as the add artist form offers them.
            add_options: vec![
                SettingField::one_of(
                    "monitor",
                    "Monitor",
                    "Which albums are monitored once the artist is added.",
                    &[
                        ("all", "All albums"),
                        ("future", "Future albums"),
                        ("missing", "Missing albums"),
                        ("existing", "Existing albums"),
                        ("first", "Only the first album"),
                        ("latest", "Only the latest album"),
                        ("none", "None"),
                    ],
                    "all",
                ),
                SettingField::integer(
                    "metadataProfileId",
                    "Metadata profile",
                    "Which albums of the artist the library keeps (Settings, Profiles); the first profile when left empty.",
                    0..=i64::from(i32::MAX),
                    0,
                ),
                SettingField::boolean(
                    "searchForMissingAlbums",
                    "Search for missing albums",
                    "Once the artist's albums are known, look for the monitored ones that have no files.",
                    false,
                ),
            ],
            title_settings: Vec::new(),
        }
    }

    fn register_settings(&self, settings: &mediarr_core::settings::SettingsStore) {
        settings.register::<settings::MusicSettings>();
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        profiles::migrations()
    }

    fn check_item_data(&self, kind: &str, data: &serde_json::Value) -> Result<(), String> {
        let number = |key: &str| data.get(key).and_then(serde_json::Value::as_i64);
        match kind {
            "track" => {
                if let Some(disc) = number("mediumNumber").filter(|disc| *disc < 1) {
                    return Err(format!("discs are counted from 1; a track cannot be on disc {disc}"));
                }
                if let Some(seconds) = number("duration").filter(|seconds| *seconds < 0) {
                    return Err(format!("a track cannot last {seconds} seconds"));
                }
            }
            "release" => {
                if let Some(count) = number("trackCount").filter(|count| *count < 0) {
                    return Err(format!("a release cannot have {count} tracks"));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MusicExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MusicExtension)
}

#[async_trait::async_trait]
impl Extension for MusicExtension {
    fn name(&self) -> &'static str {
        "music"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        Vec::new()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        if core.library().registry().get(MEDIA_TYPE).is_none() {
            return Ok(());
        }
        let artists = Arc::new(service::ArtistService::new(core.clone()));
        core.library().set_adder(MEDIA_TYPE, artists.clone());
        if let Some(lists) = core.service::<mediarr_importlists::ImportLists>() {
            lists.set_album_adder(MEDIA_TYPE, artists.clone());
        }
        if let Some(pipeline) = core.service::<mediarr_import::Pipeline>() {
            let handler = Arc::new(import::MusicImport::new(core.clone(), artists.clone()));
            pipeline.register(MEDIA_TYPE, handler.clone());
            pipeline.register_group(MEDIA_TYPE, handler);
        }
        if let Some(search) = core.service::<mediarr_releases::search::ReleaseSearch>() {
            search.set_planner(MEDIA_TYPE, Arc::new(planner::MusicPlanner));
        }
        for command in commands::all(core, &artists) {
            core.commands().register(command)?;
        }
        // Upstream refreshes artists every 24 hours, each only when it is due.
        core.scheduler().register(
            TaskDefinition::every(commands::REFRESH_ARTIST, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(12 * 3600)),
        )?;
        // And look through the artists' folders every 24 hours.
        core.scheduler().register(
            TaskDefinition::every(commands::RESCAN_FOLDERS, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(6 * 3600)),
        )?;
        core.health().register(Arc::new(RemovedArtistCheck(core.clone())));
        core.health().register(Arc::new(MergedArtistCheck(core.clone())));
        core.health().register(Arc::new(FingerprintCheck(core.clone())));
        core.provide(artists);
        Ok(())
    }
}

/// Upstream's `RemovedArtistCheck`: artists MusicBrainz no longer knows.
struct RemovedArtistCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for RemovedArtistCheck {
    fn name(&self) -> &'static str {
        "RemovedArtistCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(removed) = removed_artists(&self.0).await else { return Vec::new() };
        match removed.as_slice() {
            [] => Vec::new(),
            [one] => vec![HealthIssue {
                source: self.name().into(),
                level: Level::Error,
                message: format!("Artist {one} was removed from MusicBrainz"),
            }],
            many => vec![HealthIssue {
                source: self.name().into(),
                level: Level::Error,
                message: format!("Artists {} were removed from MusicBrainz", many.join(", ")),
            }],
        }
    }
}

/// The artists marked as gone from MusicBrainz, each with its id there.
async fn removed_artists(core: &Core) -> mediarr_core::Result<Vec<String>> {
    let artists = data::with_status(core, "deleted").await?;
    if artists.is_empty() {
        return Ok(Vec::new());
    }
    let mbids: HashMap<i64, String> = core
        .library()
        .links_of(MEDIA_TYPE, "musicbrainz")
        .await?
        .into_iter()
        .map(|(mbid, title)| (title, mbid))
        .collect();
    Ok(artists
        .into_iter()
        .map(|(id, name)| match mbids.get(&id) {
            Some(mbid) => format!("{name} (musicbrainz {mbid})"),
            None => name,
        })
        .collect())
}

/// Two artists of the library that MusicBrainz made one. The refresh of the one that went leaves
/// it as it is until one of them is deleted.
struct MergedArtistCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for MergedArtistCheck {
    fn name(&self) -> &'static str {
        "MergedArtistCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(merged) = data::merged(&self.0).await else { return Vec::new() };
        let mut out = Vec::new();
        for (id, name, mbid, into) in merged {
            let Ok(known) = data::known_as(&self.0, &into).await else { continue };
            // With the other one deleted, the next refresh brings this one up to date.
            let Some((_, other)) = known.into_iter().find(|(other, _)| *other != id) else { continue };
            out.push(HealthIssue {
                source: self.name().into(),
                level: Level::Warning,
                message: format!(
                    "MusicBrainz merged the artist {name} ({mbid}) into {other} ({into}), and both are in the \
                     library. {name} is no longer refreshed, and {other} does not get the albums {name} has. \
                     Delete the one of them you do not need"
                ),
            });
        }
        out
    }
}

/// Fingerprinting is allowed but cannot happen: fpcalc is not installed, or there is no
/// AcoustID key.
struct FingerprintCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for FingerprintCheck {
    fn name(&self) -> &'static str {
        "FingerprintCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings/music", "settings/metadata", "metadataProvider"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let settings = self.0.settings().get::<settings::MusicSettings>();
        if settings.allow_fingerprinting == settings::AllowFingerprinting::Never
            || self.0.library().title_ids(MEDIA_TYPE).await.map(|ids| ids.is_empty()).unwrap_or(true)
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        if fingerprint::locate(&settings).is_none() {
            out.push(HealthIssue {
                source: self.name().into(),
                level: Level::Notice,
                message: "Chromaprint's fpcalc was not found: music files cannot be fingerprinted".into(),
            });
        }
        if let Some(gateway) = self.0.service::<mediarr_metadata::Gateway>()
            && !gateway.has_acoustid_key()
        {
            out.push(HealthIssue {
                source: self.name().into(),
                level: Level::Notice,
                message: "There is no AcoustID key (Settings, Metadata): music files cannot be fingerprinted"
                    .into(),
            });
        }
        out
    }
}
