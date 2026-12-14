//! MusicBrainz: artists, albums, releases and tracks. Without a key.
//!
//! Read from `musicbrainz.org/ws/2`. MusicBrainz publishes a limit of one request a second
//! for each client and asks every client to name itself and say how its operator can be
//! reached; the gateway sends the contact the user entered and nothing else (see
//! [`crate::fetch`]). When its servers are busy it answers 503 with `Retry-After`, which is
//! honoured like any other request to stay away.
//!
//! MusicBrainz has no overviews and no pictures. Covers come from the Cover Art Archive.

use std::time::Duration;

use serde_json::Value;

use super::{each, float, int, mbid, small, text, year_of};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{
    Album, AlternateTitle, Artist, ArtistCredit, Hit, Label, Link, Medium, Rating, Release, ReleaseEvent,
    Track,
};
use crate::needs::Kind;
use crate::provider::{Host, Info, Lookup, MusicDetails, Provider, Query, Scope, Search};

const API: &str = "https://musicbrainz.org/ws/2";
const ID: &str = "musicbrainz";
/// The most entries one page of a list has.
const PAGE: usize = 100;

static INFO: Info = Info {
    id: ID,
    name: "MusicBrainz",
    website: "https://musicbrainz.org",
    kinds: &[Kind::Music],
    hosts: &[Host::api("musicbrainz.org", "/ws/2")],
    credentials: &[],
    limit: Limit::new(1, Duration::from_secs(1), "published by MusicBrainz: one request a second"),
    asks_for_contact: true,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct MusicBrainz;

fn ask(segments: &[&str]) -> Result<Ask> {
    Ask::get(API, segments)
}

/// A phrase as the search of MusicBrainz takes it between quotes.
fn quoted(term: &str) -> String {
    format!("\"{}\"", term.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Words with the characters the search gives a meaning to made plain.
fn plain(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for c in term.chars() {
        if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn optional(value: &Value, name: &str) -> Option<String> {
    text(value, name)
}

/// MusicBrainz rates from 0 to 5.
fn ratings(value: &Value) -> Vec<Rating> {
    float(&value["rating"], "value")
        .map(|stars| Rating::new(ID, stars * 2.0, int(&value["rating"], "votes-count")))
        .into_iter()
        .collect()
}

/// Genres, the ones most people chose first.
fn genres(value: &Value) -> Vec<String> {
    let mut listed: Vec<(i64, String)> = each(value, "genres")
        .filter_map(|g| Some((int(g, "count").unwrap_or(0), text(g, "name")?)))
        .collect();
    listed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    listed.into_iter().map(|(_, name)| name).collect()
}

fn links(value: &Value) -> Vec<Link> {
    each(value, "relations")
        .filter_map(|relation| {
            Some(Link { kind: text(relation, "type")?, url: text(&relation["url"], "resource")? })
        })
        .collect()
}

fn credits(value: &Value) -> Vec<ArtistCredit> {
    each(value, "artist-credit")
        .filter_map(|credit| {
            Some(ArtistCredit {
                ids: text(&credit["artist"], "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                name: text(credit, "name").or_else(|| text(&credit["artist"], "name"))?,
                join_phrase: credit["joinphrase"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

fn written(credits: &[ArtistCredit]) -> Option<String> {
    let all: String = credits.iter().map(|c| format!("{}{}", c.name, c.join_phrase)).collect();
    Some(all).filter(|all| !all.is_empty())
}

fn album(group: &Value) -> Option<Album> {
    Some(Album {
        ids: crate::model::id(ID, text(group, "id")?),
        title: text(group, "title")?,
        disambiguation: optional(group, "disambiguation"),
        kind: optional(group, "primary-type"),
        secondary_types: each(group, "secondary-types")
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect(),
        release_date: optional(group, "first-release-date"),
        genres: genres(group),
        ratings: ratings(group),
        links: links(group),
        artists: credits(group),
        sources: vec![ID.into()],
        ..Album::default()
    })
}

fn track(entry: &Value) -> Option<Track> {
    let mut ids = crate::model::id(ID, text(entry, "id")?);
    if let Some(recording) = text(&entry["recording"], "id") {
        ids.insert("recording".into(), recording);
    }
    Some(Track {
        ids,
        title: text(entry, "title").or_else(|| text(&entry["recording"], "title"))?,
        number: text(entry, "number").unwrap_or_default(),
        position: small(entry, "position").unwrap_or(0),
        duration_ms: int(entry, "length").or_else(|| int(&entry["recording"], "length")),
        artists: credits(entry),
    })
}

fn release(entry: &Value) -> Option<Release> {
    let media: Vec<Medium> = each(entry, "media")
        .map(|medium| {
            let tracks: Vec<Track> = each(medium, "tracks").filter_map(track).collect();
            Medium {
                position: small(medium, "position").unwrap_or(0),
                title: optional(medium, "title"),
                format: optional(medium, "format"),
                track_count: small(medium, "track-count").unwrap_or(tracks.len() as i32),
                tracks,
            }
        })
        .collect();
    let lengths: Vec<i64> = media.iter().flat_map(|m| &m.tracks).filter_map(|t| t.duration_ms).collect();
    Some(Release {
        ids: crate::model::id(ID, text(entry, "id")?),
        title: text(entry, "title")?,
        status: optional(entry, "status"),
        disambiguation: optional(entry, "disambiguation"),
        country: optional(entry, "country"),
        release_date: optional(entry, "date"),
        events: each(entry, "release-events")
            .map(|event| ReleaseEvent {
                country: each(&event["area"], "iso-3166-1-codes")
                    .find_map(|c| c.as_str().map(str::to_string)),
                date: optional(event, "date"),
            })
            .collect(),
        labels: each(entry, "label-info")
            .filter_map(|info| {
                Some(Label {
                    name: text(&info["label"], "name")?,
                    catalog_number: optional(info, "catalog-number"),
                    ids: text(&info["label"], "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                })
            })
            .collect(),
        barcode: optional(entry, "barcode"),
        packaging: optional(entry, "packaging"),
        language: optional(&entry["text-representation"], "language"),
        artists: credits(entry),
        track_count: media.iter().map(|m| m.track_count).sum(),
        duration_ms: (!lengths.is_empty()).then(|| lengths.iter().sum()),
        media,
    })
}

fn artist(found: &Value) -> Result<Artist> {
    let missing = || Error::unexpected(INFO.name, "an artist without a name or identifier");
    let span = &found["life-span"];
    Ok(Artist {
        ids: crate::model::id(ID, text(found, "id").ok_or_else(missing)?),
        name: text(found, "name").ok_or_else(missing)?,
        sort_name: optional(found, "sort-name"),
        disambiguation: optional(found, "disambiguation"),
        kind: optional(found, "type"),
        gender: optional(found, "gender"),
        country: optional(found, "country"),
        area: optional(&found["area"], "name"),
        begin: optional(span, "begin"),
        end: optional(span, "end"),
        ended: span["ended"].as_bool().unwrap_or(false),
        genres: genres(found),
        ratings: ratings(found),
        aliases: each(found, "aliases")
            .filter_map(|alias| {
                Some(AlternateTitle {
                    title: text(alias, "name")?,
                    language: optional(alias, "locale"),
                    kind: optional(alias, "type"),
                    source: ID.into(),
                    ..AlternateTitle::default()
                })
            })
            .collect(),
        links: links(found),
        sources: vec![ID.into()],
        ..Artist::default()
    })
}

fn artist_hit(found: &Value) -> Option<Hit> {
    let begin = optional(&found["life-span"], "begin");
    Some(Hit {
        source: ID.into(),
        ids: crate::model::id(ID, text(found, "id")?),
        title: text(found, "name")?,
        year: year_of(begin.as_deref()),
        date: begin,
        kind: optional(found, "type"),
        disambiguation: optional(found, "disambiguation"),
        country: optional(found, "country"),
        status: found["life-span"]["ended"]
            .as_bool()
            .map(|ended| if ended { "ended" } else { "active" }.to_string()),
        score: float(found, "score"),
        ..Hit::default()
    })
}

fn album_hit(group: &Value) -> Option<Hit> {
    let released = optional(group, "first-release-date");
    Some(Hit {
        source: ID.into(),
        ids: crate::model::id(ID, text(group, "id")?),
        title: text(group, "title")?,
        year: year_of(released.as_deref()),
        date: released,
        kind: optional(group, "primary-type"),
        disambiguation: optional(group, "disambiguation"),
        artist: written(&credits(group)),
        score: float(group, "score"),
        ..Hit::default()
    })
}

/// Reads a list page by page until all of it is there. `list` and `count` name the fields
/// the entries and their total are in.
async fn pages(
    session: &Session,
    build: impl Fn(usize) -> Result<Ask>,
    list: &str,
    count: &str,
) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    // No artist has anywhere near this many pages of albums; the bound is there so that a
    // total that is wrong cannot keep us asking.
    for _ in 0..200 {
        let page = session.json(Class::Children, build(all.len())?).await?;
        let entries: Vec<Value> = each(&page, list).cloned().collect();
        let total = int(&page, count).and_then(|total| usize::try_from(total).ok()).unwrap_or(0);
        let came = entries.len();
        all.extend(entries);
        if came == 0 || all.len() >= total {
            break;
        }
    }
    Ok(all)
}

#[async_trait::async_trait]
impl Provider for MusicBrainz {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn test(&self, session: &Session) -> Result<String> {
        let ask = ask(&["artist"])?.query("query", "test").query("limit", "1").query("fmt", "json");
        let found = session.json(Class::Search, ask).await?;
        Ok(format!("MusicBrainz answered a search with {} artists", int(&found, "count").unwrap_or(0)))
    }

    fn search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn lookup(&self) -> Option<&dyn Lookup> {
        Some(self)
    }

    fn music(&self) -> Option<&dyn MusicDetails> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl Search for MusicBrainz {
    async fn search(&self, session: &Session, _kind: Kind, query: &Query) -> Result<Vec<Hit>> {
        let limit = query.limit.clamp(1, PAGE).to_string();
        let (path, words, list, hit): (_, _, _, fn(&Value) -> Option<Hit>) = match query.scope {
            Scope::Title => ("artist", plain(&query.term), "artists", artist_hit),
            Scope::Item => {
                let mut words = format!("releasegroup:{}", quoted(&query.term));
                if let Some(artist) = query.artist.as_deref().filter(|a| !a.trim().is_empty()) {
                    words.push_str(&format!(" AND artist:{}", quoted(artist)));
                }
                ("release-group", words, "release-groups", album_hit)
            }
        };
        let ask = ask(&[path])?.query("query", &words).query("limit", &limit).query("fmt", "json");
        let found = session.json(Class::Search, ask).await?;
        Ok(each(&found, list)
            .filter_map(hit)
            .filter(|hit| query.year.is_none() || hit.year == query.year)
            .collect())
    }
}

#[async_trait::async_trait]
impl Lookup for MusicBrainz {
    fn schemes(&self, _kind: Kind) -> &'static [&'static str] {
        &[ID]
    }

    async fn lookup(&self, session: &Session, _kind: Kind, scheme: &str, id: &str) -> Result<Vec<Hit>> {
        if scheme != ID {
            return Err(Error::invalid(format!(
                "MusicBrainz cannot find an artist by a {scheme} identifier"
            )));
        }
        match session.json(Class::Details, artist_ask(&mbid(id)?)?).await {
            Ok(found) => Ok(artist_hit(&found).into_iter().collect()),
            Err(Error::NotFound(_)) => Ok(Vec::new()),
            Err(other) => Err(other),
        }
    }
}

fn artist_ask(id: &str) -> Result<Ask> {
    Ok(ask(&["artist", id])?.query("inc", "aliases genres ratings url-rels").query("fmt", "json"))
}

#[async_trait::async_trait]
impl MusicDetails for MusicBrainz {
    async fn artist(&self, session: &Session, id: &str) -> Result<Artist> {
        let id = mbid(id)?;
        let mut artist = artist(&session.json(Class::Details, artist_ask(&id)?).await?)?;
        let groups = pages(
            session,
            |offset| {
                Ok(ask(&["release-group"])?
                    .query("artist", &id)
                    .query("inc", "genres ratings")
                    .query("limit", &PAGE.to_string())
                    .query("offset", &offset.to_string())
                    .query("fmt", "json"))
            },
            "release-groups",
            "release-group-count",
        )
        .await?;
        artist.albums = groups.iter().filter_map(album).collect();
        Ok(artist)
    }

    async fn album(&self, session: &Session, id: &str) -> Result<Album> {
        let id = mbid(id)?;
        let group = ask(&["release-group", &id])?
            .query("inc", "artist-credits genres ratings url-rels")
            .query("fmt", "json");
        let group = session.json(Class::Details, group).await?;
        let mut album = album(&group)
            .ok_or_else(|| Error::unexpected(INFO.name, "a release group without a title or identifier"))?;
        let releases = pages(
            session,
            |offset| {
                Ok(ask(&["release"])?
                    .query("release-group", &id)
                    .query("inc", "recordings media labels artist-credits")
                    .query("limit", &PAGE.to_string())
                    .query("offset", &offset.to_string())
                    .query("fmt", "json"))
            },
            "releases",
            "release-count",
        )
        .await?;
        album.releases = releases.iter().filter_map(release).collect();
        Ok(album)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_words_cannot_change_what_is_searched() {
        assert_eq!(plain("portishead"), "portishead");
        assert_eq!(plain("AC/DC: Live!"), "AC\\/DC\\: Live\\!");
        assert_eq!(quoted("third"), "\"third\"");
        assert_eq!(quoted("say \"hi\" \\ bye"), "\"say \\\"hi\\\" \\\\ bye\"");
    }
}
