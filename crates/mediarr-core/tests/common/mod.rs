//! Media types and services shared by the core's integration tests.
//!
//! The two media types here exist only in tests. `film` has nothing below a title; `show` has
//! seasons and episodes. Between them they exercise both shapes the core has to carry.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mediarr_core::events::EventBus;
use mediarr_core::media::library::{Library, NewItem, NewTitle, NewVersion};
use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaRegistry, MediaTypeDescriptor, SettingField, SortKey,
};
use mediarr_core::migrations;
use mediarr_core::root_folders::{NewRootFolder, RootFolder, RootFolders};
use mediarr_core::tags::Tags;
use mediarr_db::MigrationSet;
use mediarr_fs::{Fs, FsConfig};
use mediarr_testkit::TestDb;

pub struct Films;

impl MediaModule for Films {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: "film".into(),
            area: "films".into(),
            label: "Film".into(),
            plural: "Films".into(),
            title_label: "Film".into(),
            title_plural: "Films".into(),
            icon: "film".into(),
            icon_path: "M3 4h18v16H3z".into(),
            item_kinds: Vec::new(),
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("runtime", "Runtime", DataKind::Integer).in_list().sortable(),
                DataField::new("studio", "Studio", DataKind::Text).sortable(),
                DataField::new("premiere", "Premiere", DataKind::Date).sortable(),
            ],
            version_fields: vec![
                SettingField::one_of(
                    "cut",
                    "Cut",
                    "Which cut of the film this version is.",
                    &[("theatrical", "Theatrical"), ("extended", "Extended")],
                    "theatrical",
                ),
                SettingField::boolean(
                    "subtitled",
                    "Subtitled",
                    "Whether this version carries subtitles.",
                    false,
                ),
            ],
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
                SortKey::new("data.runtime", "Runtime"),
                SortKey::new("data.studio", "Studio"),
                SortKey::new("data.premiere", "Premiere"),
            ],
        }
    }
}

pub struct Shows;

impl MediaModule for Shows {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: "show".into(),
            area: "shows".into(),
            label: "Show".into(),
            plural: "Shows".into(),
            title_label: "Show".into(),
            title_plural: "Shows".into(),
            icon: "tv".into(),
            icon_path: "M3 6h18v12H3z".into(),
            item_kinds: vec![
                ItemKind::new("season", "Season", "Seasons", true),
                ItemKind::new("episode", "Episode", "Episodes", true)
                    .fields(vec![DataField::new("aired", "Aired", DataKind::Date).in_list()]),
            ],
            default_version_name: "Standard".into(),
            title_fields: Vec::new(),
            version_fields: Vec::new(),
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
            ],
        }
    }
}

pub fn registry() -> MediaRegistry {
    MediaRegistry::new(vec![Arc::new(Films), Arc::new(Shows)]).unwrap()
}

/// Core services on a fresh database, with a data directory and library folders in a
/// temporary directory that is removed with the bed.
pub struct Bed {
    pub db: TestDb,
    pub events: EventBus,
    pub tags: Tags,
    pub library: Library,
    pub roots: RootFolders,
    pub fs: Fs,
    pub dir: tempfile::TempDir,
}

impl Bed {
    pub async fn new() -> Self {
        Self::with(false).await
    }

    pub async fn with(safe_mode: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The real location: temporary directories are behind a link on some systems.
        let base = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(base.join("data")).unwrap();
        let fs = Fs::new(FsConfig { safe_mode, app_data: base.join("data") });
        let db = TestDb::empty().await;
        db.migrate(MigrationSet::new().extend(migrations::all()).unwrap()).await.unwrap();
        let events = EventBus::default();
        let tags = Tags::new(db.db().clone(), events.clone());
        let library = Library::new(db.db().clone(), events.clone(), tags.clone(), registry());
        let roots =
            RootFolders::new(db.db().clone(), fs.clone(), events.clone(), registry(), library.clone());
        Self { db, events, tags, library, roots, fs, dir }
    }

    pub fn base(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    /// Creates a directory under the bed and returns its path.
    pub fn folder(&self, name: &str) -> PathBuf {
        let path = self.base().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    pub async fn root(&self, media_type: &str, name: &str) -> RootFolder {
        let path = self.folder(name);
        self.roots
            .add(NewRootFolder { media_type: media_type.into(), path: text(&path), name: None })
            .await
            .unwrap()
    }
}

pub fn text(path: &Path) -> String {
    path.display().to_string()
}

pub fn version(name: &str, root_folder_id: i64) -> NewVersion {
    NewVersion {
        name: name.into(),
        root_folder_id,
        folder: None,
        profile_id: None,
        monitored: true,
        data: serde_json::Value::Null,
        tags: Vec::new(),
    }
}

pub fn film(name: &str, year: i32, foreign_id: &str, versions: Vec<NewVersion>) -> NewTitle {
    NewTitle {
        media_type: "film".into(),
        foreign_id: foreign_id.into(),
        name: name.into(),
        sort_name: None,
        year: Some(year),
        overview: None,
        data: serde_json::Value::Null,
        items: Vec::new(),
        versions,
        tags: Vec::new(),
    }
}

pub fn episode(number: i32, name: &str) -> NewItem {
    NewItem {
        kind: "episode".into(),
        number: Some(number),
        name: name.into(),
        foreign_id: None,
        data: serde_json::Value::Null,
        children: Vec::new(),
    }
}

pub fn season(number: i32, episodes: Vec<NewItem>) -> NewItem {
    NewItem {
        kind: "season".into(),
        number: Some(number),
        name: format!("Season {number}"),
        foreign_id: None,
        data: serde_json::Value::Null,
        children: episodes,
    }
}

pub fn show(name: &str, foreign_id: &str, items: Vec<NewItem>, versions: Vec<NewVersion>) -> NewTitle {
    NewTitle {
        media_type: "show".into(),
        foreign_id: foreign_id.into(),
        name: name.into(),
        sort_name: None,
        year: None,
        overview: None,
        data: serde_json::Value::Null,
        items,
        versions,
        tags: Vec::new(),
    }
}
