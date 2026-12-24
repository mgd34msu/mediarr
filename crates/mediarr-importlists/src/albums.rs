//! The albums music lists name of artists the library already has (upstream Lidarr's
//! `ProcessAlbumReport`): one the library has is monitored and searched for, one it lacks is
//! added.

use std::collections::{BTreeMap, HashMap};

use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::media::library::{Item, TitleDetail};
use serde_json::{Value, json};

use crate::error::Result;
use crate::exclusions::ExclusionSet;
use crate::model::{ALBUM_LINK, ALBUM_TITLE};
use crate::service::ImportLists;
use crate::sync::same_name;

/// The music module's command that looks for releases of albums (`{"albumIds": [..]}`).
const ALBUM_SEARCH: &str = "AlbumSearch";

/// Adds an album to an artist of the library, which only the media type's module can do.
#[async_trait::async_trait]
pub trait AlbumAdder: std::fmt::Debug + Send + Sync + 'static {
    /// Adds the album with this MusicBrainz release group id, monitored, and looks for it
    /// when `search` is set.
    async fn add(&self, album_mbid: &str, search: bool) -> mediarr_core::Result<()>;
}

/// An album as a list names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NamedAlbum {
    /// By its MusicBrainz release group id.
    Id(String),
    Title(String),
}

impl NamedAlbum {
    /// The album the links of a list's title name, if they name one.
    pub(crate) fn of(links: &BTreeMap<String, String>) -> Option<Self> {
        match (links.get(ALBUM_LINK), links.get(ALBUM_TITLE)) {
            (Some(id), _) => Some(Self::Id(id.clone())),
            (None, Some(title)) => Some(Self::Title(title.clone())),
            _ => None,
        }
    }

    /// As the options of adding an artist name it.
    pub(crate) fn json(&self) -> Value {
        match self {
            Self::Id(id) => json!({ "id": id }),
            Self::Title(title) => json!({ "title": title }),
        }
    }

    /// The album of an artist's items that this means: the one with the id, or the only one
    /// of the title.
    pub(crate) fn find<'a>(&self, items: &'a [Item]) -> Option<&'a Item> {
        let mut found = items.iter().filter(|item| item.kind == "album").filter(|album| match self {
            Self::Id(id) => album.foreign_id.as_ref().is_some_and(|f| f.eq_ignore_ascii_case(id)),
            Self::Title(title) => same_name(&album.name, title),
        });
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
}

impl ImportLists {
    /// Has an album that a list names of an artist of the library monitored, in every version
    /// and only once, so that what is changed afterwards stays. One the library lacks is
    /// added. `read` holds the artists looked at in this round.
    pub(crate) async fn want_album(
        &self,
        media_type: &str,
        title_id: i64,
        album: &NamedAlbum,
        search: bool,
        excluded: &ExclusionSet,
        read: &mut HashMap<i64, TitleDetail>,
    ) -> Result<()> {
        let library = &self.inner.library;
        if let std::collections::hash_map::Entry::Vacant(entry) = read.entry(title_id) {
            entry.insert(library.get_title(title_id).await?);
        }
        let Some(detail) = read.get(&title_id) else { return Ok(()) };
        // What the artist was added with is not applied yet, and would undo this.
        if !detail.title.data["addOptions"].is_null() {
            return Ok(());
        }
        let Some(found) = album.find(&detail.items) else {
            let (NamedAlbum::Id(id), Some(adder)) = (album, self.album_adder(media_type)) else {
                tracing::debug!(artist = %detail.title.name, ?album, "an album an import list names is not in the library");
                return Ok(());
            };
            adder.add(id, search).await?;
            // Asked for from now on: whoever stops monitoring it is not overruled the next time.
            let detail = library.get_title(title_id).await?;
            if let Some(added) = album.find(&detail.items) {
                self.store().set_album_asked(added.id).await?;
            }
            read.insert(title_id, detail);
            return Ok(());
        };
        // A list that names an album by its title can mean one that is excluded by its id.
        let id = found.foreign_id.iter().map(|id| (ALBUM_LINK.to_string(), id.clone())).collect();
        if excluded.contains(&id) || self.store().album_asked(found.id).await? {
            return Ok(());
        }
        let off: Vec<i64> =
            detail.title.versions.iter().map(|v| v.id).filter(|v| !found.monitored_in.contains(v)).collect();
        if !off.is_empty() {
            self.inner.events.allow_change()?;
            for version in off {
                library.set_items_monitored(version, &[found.id], true, true).await?;
            }
            tracing::info!(artist = %detail.title.name, album = %found.name, "monitoring an album an import list names");
            if search && detail.title.versions.iter().any(|v| v.monitored) {
                self.inner
                    .core
                    .commands()
                    .push(ALBUM_SEARCH, json!({ "albumIds": [found.id] }), Priority::Normal, Trigger::System)
                    .await?;
            }
        }
        self.store().set_album_asked(found.id).await
    }
}
