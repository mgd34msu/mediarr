//! The Cover Art Archive: covers of albums, by their MusicBrainz identifiers. Without a key.
//!
//! Asked at `coverartarchive.org`, which answers with a redirect to the Internet Archive
//! (`archive.org` and the servers under it), where both the lists and the pictures are. The
//! archive publishes no limit that is in force; four requests a second is what we allow
//! ourselves.

use std::time::Duration;

use super::{each, mbid, text};
use crate::cache::Class;
use crate::error::Result;
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{Image, ImageKind};
use crate::needs::Kind;
use crate::provider::{Artwork, Host, Info, Provider, Scope};

const API: &str = "https://coverartarchive.org";
const ID: &str = "coverartarchive";
/// A release group that has had a cover for many years: what the test asks for.
const KNOWN: &str = "163339ab-813b-3d29-bba8-e1d5acf63cab";

static INFO: Info = Info {
    id: ID,
    name: "Cover Art Archive",
    website: "https://coverartarchive.org",
    kinds: &[Kind::Music],
    hosts: &[Host::images("coverartarchive.org"), Host::images("archive.org").with_subdomains()],
    credentials: &[],
    limit: Limit::new(4, Duration::from_secs(1), "chosen here: the archive has no limit in force"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CoverArtArchive;

async fn covers(session: &Session, id: &str) -> Result<Vec<Image>> {
    let listed = session.json(Class::Artwork, Ask::get(API, &["release-group", &mbid(id)?])?).await?;
    Ok(each(&listed, "images")
        .filter_map(|entry| {
            let kinds: Vec<&str> = each(entry, "types").filter_map(|kind| kind.as_str()).collect();
            let kind = if entry["front"].as_bool() == Some(true) || kinds.contains(&"Front") {
                ImageKind::Cover
            } else if kinds.contains(&"Medium") {
                ImageKind::Disc
            } else {
                ImageKind::Other
            };
            // The archive writes its own addresses with http; the pictures are served over https.
            let url = text(entry, "image")?.replacen("http://", "https://", 1);
            Some(Image::new(kind, url, ID))
        })
        .collect())
}

#[async_trait::async_trait]
impl Provider for CoverArtArchive {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn test(&self, session: &Session) -> Result<String> {
        Ok(format!(
            "the Cover Art Archive lists {} pictures for a known album",
            covers(session, KNOWN).await?.len()
        ))
    }

    fn artwork(&self) -> Option<&dyn Artwork> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl Artwork for CoverArtArchive {
    fn artwork_scheme(&self, _kind: Kind) -> Option<&'static str> {
        Some("musicbrainz")
    }

    /// The archive has covers of albums and nothing about artists.
    async fn artwork(&self, session: &Session, _kind: Kind, scope: Scope, id: &str) -> Result<Vec<Image>> {
        match scope {
            Scope::Item => covers(session, id).await,
            Scope::Title => Ok(Vec::new()),
        }
    }
}
