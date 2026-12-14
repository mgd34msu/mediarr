//! fanart.tv: artwork for films, series and music, with the user's own key.
//!
//! Read from `webservice.fanart.tv/v3`; pictures are on `assets.fanart.tv`. The key goes in
//! the `api-key` header, and a personal client key, when the user has one beside a project
//! key, in `client-key`. fanart.tv publishes no limit; four requests a second is what we
//! allow ourselves.

use std::time::Duration;

use serde_json::Value;

use super::{each, float, mbid, number_id, text};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{Image, ImageKind};
use crate::needs::Kind;
use crate::provider::{Artwork, Credential, Host, Info, Provider, Scope};

const API: &str = "https://webservice.fanart.tv/v3";
const ID: &str = "fanart";

static INFO: Info = Info {
    id: ID,
    name: "fanart.tv",
    website: "https://fanart.tv",
    kinds: &[Kind::Movie, Kind::Series, Kind::Music],
    hosts: &[Host::api("webservice.fanart.tv", "/v3"), Host::images("assets.fanart.tv")],
    credentials: &[
        Credential { name: "apiKey", label: "API key", required: true },
        Credential { name: "clientKey", label: "Personal client key, beside a project key", required: false },
    ],
    limit: Limit::new(4, Duration::from_secs(1), "chosen here: fanart.tv publishes no limit"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct FanartTv;

/// What each list of an answer holds.
const LISTS: [(&str, ImageKind); 26] = [
    ("movieposter", ImageKind::Poster),
    ("moviebackground", ImageKind::Fanart),
    ("moviebanner", ImageKind::Banner),
    ("hdmovielogo", ImageKind::Logo),
    ("movielogo", ImageKind::Logo),
    ("hdmovieclearart", ImageKind::Clearart),
    ("movieart", ImageKind::Clearart),
    ("moviethumb", ImageKind::Thumb),
    ("moviedisc", ImageKind::Disc),
    ("tvposter", ImageKind::Poster),
    ("showbackground", ImageKind::Fanart),
    ("tvbanner", ImageKind::Banner),
    ("hdtvlogo", ImageKind::Logo),
    ("clearlogo", ImageKind::Logo),
    ("hdclearart", ImageKind::Clearart),
    ("clearart", ImageKind::Clearart),
    ("tvthumb", ImageKind::Thumb),
    ("seasonposter", ImageKind::Poster),
    ("seasonbanner", ImageKind::Banner),
    ("seasonthumb", ImageKind::Thumb),
    ("characterart", ImageKind::Other),
    ("artistthumb", ImageKind::Poster),
    ("artistbackground", ImageKind::Fanart),
    ("hdmusiclogo", ImageKind::Logo),
    ("musiclogo", ImageKind::Logo),
    ("musicbanner", ImageKind::Banner),
];

fn image(entry: &Value, kind: ImageKind) -> Option<Image> {
    let mut image = Image::new(kind, text(entry, "url")?, ID);
    image.language = text(entry, "lang").filter(|lang| lang != "00");
    image.season = text(entry, "season").and_then(|season| season.parse().ok());
    image.score = float(entry, "likes");
    Some(image)
}

fn images(found: &Value) -> Vec<Image> {
    let mut out = Vec::new();
    for (list, kind) in LISTS {
        out.extend(each(found, list).filter_map(|entry| image(entry, kind)));
    }
    out
}

/// The covers and disc pictures of the albums in an answer; of one album when `only` is given.
fn album_images(found: &Value, only: Option<&str>) -> Vec<Image> {
    let mut out = Vec::new();
    for (id, album) in found["albums"].as_object().into_iter().flatten() {
        if only.is_some_and(|only| only != id) {
            continue;
        }
        out.extend(each(album, "albumcover").filter_map(|entry| image(entry, ImageKind::Cover)));
        out.extend(each(album, "cdart").filter_map(|entry| image(entry, ImageKind::Disc)));
    }
    out
}

#[async_trait::async_trait]
impl Provider for FanartTv {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn sign(&self, session: &Session, ask: Ask) -> Result<Ask> {
        let ask = ask.secret_header("api-key", &session.key("apiKey")?);
        Ok(match session.credential("clientKey") {
            Some(client) => ask.secret_header("client-key", &client),
            None => ask,
        })
    }

    async fn test(&self, session: &Session) -> Result<String> {
        // A film fanart.tv has had pictures of for many years.
        match session.json(Class::Artwork, Ask::get(API, &["movies", "603"])?).await {
            Ok(found) => Ok(format!(
                "fanart.tv accepted the key and lists {} pictures of a known film",
                images(&found).len()
            )),
            Err(Error::NotFound(_)) => Ok("fanart.tv accepted the key".to_string()),
            Err(other) => Err(other),
        }
    }

    fn artwork(&self) -> Option<&dyn Artwork> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl Artwork for FanartTv {
    fn artwork_scheme(&self, kind: Kind) -> Option<&'static str> {
        Some(match kind {
            Kind::Movie => "tmdb",
            Kind::Series => "tvdb",
            Kind::Music => "musicbrainz",
        })
    }

    async fn artwork(&self, session: &Session, kind: Kind, scope: Scope, id: &str) -> Result<Vec<Image>> {
        match (kind, scope) {
            (Kind::Movie, _) => {
                let found = session
                    .json(Class::Artwork, Ask::get(API, &["movies", &number_id("TMDB", id)?])?)
                    .await?;
                Ok(images(&found))
            }
            (Kind::Series, _) => {
                let found =
                    session.json(Class::Artwork, Ask::get(API, &["tv", &number_id("TVDB", id)?])?).await?;
                Ok(images(&found))
            }
            (Kind::Music, Scope::Title) => {
                let found = session.json(Class::Artwork, Ask::get(API, &["music", &mbid(id)?])?).await?;
                Ok(images(&found))
            }
            (Kind::Music, Scope::Item) => {
                let id = mbid(id)?;
                let found = session.json(Class::Artwork, Ask::get(API, &["music", "albums", &id])?).await?;
                Ok(album_images(&found, Some(&id)))
            }
        }
    }
}
