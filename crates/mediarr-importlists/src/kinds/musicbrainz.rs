//! A MusicBrainz series: the albums (release groups) and artists it holds (upstream Lidarr's
//! `MusicBrainzSeries`).
//!
//! Upstream reads the series through a Servarr-operated host. Mediarr asks MusicBrainz
//! itself, through the metadata gateway and its rate limit of one request a second.

use mediarr_metadata::fetch::Mode;
use serde_json::Value;

use super::util::{self, string};
use super::{Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType, mbid_of};

const API: &str = "https://musicbrainz.org/ws/2";

/// The most release groups of a series whose artists are asked for (one request each).
const MOST: usize = 200;

pub const SERIES: Implementation = Implementation {
    id: "MusicBrainzSeries",
    name: "MusicBrainz Series",
    description: "The albums and artists of a MusicBrainz series.",
    info_url: "https://musicbrainz.org/search?type=series",
    list_type: ListType::Other,
    min_refresh: hours(12),
    serves: &[ListKind::Music],
    fields: || {
        vec![
            Field::text(
                "seriesId",
                "Series ID",
                "The id at the end of the MusicBrainz address of the series (for example 4b5f2897-9b05-4799-b895-6620e27143e7).",
                "",
            )
            .required(),
        ]
    },
    source: || Box::new(Series),
};

struct Series;

async fn ask(cx: &Context, path: &str, inc: &str) -> Result<Value> {
    Ok(cx
        .gateway()?
        .provider_json(
            "musicbrainz",
            &format!("{API}/{path}"),
            &[("inc", inc), ("fmt", "json")],
            &[],
            &[],
            Mode::Normal,
        )
        .await?)
}

#[async_trait::async_trait]
impl Source for Series {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        match mbid_of(text(s, "seriesId")) {
            Some(_) => Vec::new(),
            None => vec![("seriesId".into(), "must be a MusicBrainz id".into())],
        }
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let id = mbid_of(text(s, "seriesId"))
            .ok_or_else(|| Error::invalid("the series id is not a MusicBrainz id"))?;
        let series = ask(cx, &format!("series/{id}"), "release-group-rels+artist-rels").await?;
        let mut items = Vec::new();
        let mut groups = 0;
        let mut more = false;
        for relation in util::entries("MusicBrainz", &series, &["relations"])? {
            if let Some(artist) = relation.get("artist").filter(|a| a.is_object()) {
                let item = ListItem::artist(&string(&artist["name"]), artist["id"].as_str());
                if item.is_valid() {
                    items.push(item);
                }
                continue;
            }
            let Some(group) = relation.get("release_group").filter(|g| g.is_object()) else { continue };
            let Some(group_id) = group["id"].as_str().and_then(mbid_of) else { continue };
            if groups == MOST {
                more = true;
                continue;
            }
            groups += 1;
            // The relations of a series do not carry who made each album.
            let detail = ask(cx, &format!("release-group/{group_id}"), "artist-credits").await?;
            let Some(artist) =
                detail["artist-credit"].as_array().and_then(|c| c.first()).map(|c| &c["artist"])
            else {
                continue;
            };
            let mut item = ListItem::artist(&string(&artist["name"]), artist["id"].as_str())
                .with_album(&string(&group["title"]), Some(&group_id));
            item.year = string(&detail["first-release-date"]).get(..4).and_then(|y| y.parse().ok());
            if item.is_valid() {
                items.push(item);
            }
        }
        Ok(Fetched::paged(items, more))
    }
}
