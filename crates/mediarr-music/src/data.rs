//! What an artist keeps of its metadata: the title's data, its albums, their releases and
//! the releases' tracks as items, the identifiers, and how names are built from them
//! (upstream Lidarr's `Artist`, `ArtistMetadata`, `Album`, `AlbumRelease`, `Medium` and
//! `Track`).
//!
//! Items are nested album, release, track. An album's identifier is its MusicBrainz release
//! group, a release's its MusicBrainz release, a track's its MusicBrainz track; the recording
//! a track is of is kept in its data, since the same recording appears on many releases.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Core;
use mediarr_core::entity::{item, title, title_link};
use mediarr_core::media::library::{Item, NewItem, Title, TitleDetail};
use mediarr_metadata::model::{Album, Artist, ArtistCredit, Image, ImageKind, Release, Track};
use mediarr_releases::naming::{NamingAlbum, NamingMedium, NamingTitle, NamingTrack};
use serde_json::{Value, json};

/// MusicBrainz's "Various Artists" (upstream `DistanceCalculator.VariousArtistIds`).
pub const VARIOUS_ARTISTS: &str = "89ad4ac3-39f7-470e-963a-56509c546377";

/// A field of the data of the titles, as text; null where a title has none.
fn data_field(core: &Core, field: &'static str) -> mediarr_db::sea_orm::sea_query::Expr {
    use mediarr_db::sea_orm::DbBackend;
    use mediarr_db::sea_orm::sea_query::Expr;
    use mediarr_db::sea_orm::sea_query::extension::{postgres, sqlite};

    let data = Expr::col(title::Column::Data);
    match core.db().db_backend() {
        DbBackend::Postgres => postgres::PgExpr::cast_json_field(data, field),
        _ => sqlite::SqliteExpr::cast_json_field(data, field),
    }
}

/// The artists whose status is this one, in the order of their names, without their data.
pub(crate) async fn with_status(core: &Core, status: &str) -> mediarr_core::Result<Vec<(i64, String)>> {
    // Here, because `ExprTrait` gives numbers a second `max`.
    use mediarr_db::sea_orm::sea_query::ExprTrait;
    use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

    Ok(title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column(title::Column::Name)
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(data_field(core, "status").eq(status))
        .order_by_asc(title::Column::SortKey)
        .into_tuple()
        .all(core.db().conn())
        .await?)
}

/// Kept in the data of an artist that MusicBrainz merged into another one of the library: the id
/// it answers with for it, which is the other one's.
pub(crate) const MERGED_INTO: &str = "mergedInto";

/// The artists with [`MERGED_INTO`] in their data, in the order of their names: id, name,
/// MusicBrainz id they were added under, and the one they were merged into.
pub(crate) async fn merged(core: &Core) -> mediarr_core::Result<Vec<(i64, String, String, String)>> {
    use mediarr_db::sea_orm::sea_query::ExprTrait;
    use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

    let found: Vec<(i64, String, String, String)> = title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column(title::Column::Name)
        .column(title::Column::ForeignId)
        .column_as(data_field(core, MERGED_INTO), "into")
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(data_field(core, MERGED_INTO).is_not_null())
        .order_by_asc(title::Column::SortKey)
        .into_tuple()
        .all(core.db().conn())
        .await?;
    Ok(found
        .into_iter()
        .map(|(id, name, foreign, into)| {
            (id, name, foreign.strip_prefix("musicbrainz:").unwrap_or(&foreign).to_string(), into)
        })
        .collect())
}

/// The artists of the library with this MusicBrainz id: first the one that was added under it,
/// then those that took it on since, the oldest first.
pub(crate) async fn known_as(core: &Core, mbid: &str) -> mediarr_core::Result<Vec<(i64, String)>> {
    use mediarr_db::sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect};

    let linked: Vec<i64> = title_link::Entity::find()
        .select_only()
        .column(title_link::Column::TitleId)
        .filter(title_link::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(title_link::Column::Source.eq("musicbrainz"))
        .filter(title_link::Column::Value.eq(mbid))
        .into_tuple()
        .all(core.db().conn())
        .await?;
    let own = format!("musicbrainz:{mbid}");
    let mut found: Vec<(i64, String, String)> = title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column(title::Column::Name)
        .column(title::Column::ForeignId)
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(
            Condition::any()
                .add(title::Column::ForeignId.eq(own.as_str()))
                .add(title::Column::Id.is_in(linked)),
        )
        .into_tuple()
        .all(core.db().conn())
        .await?;
    found.sort_by_key(|(id, _, foreign)| (*foreign != own, *id));
    Ok(found.into_iter().map(|(id, name, _)| (id, name)).collect())
}

/// The artists of the library that have some of these albums, each with those it has. That of
/// `title_id` is left out.
pub(crate) async fn holders(
    core: &Core,
    title_id: Option<i64>,
    albums: &[String],
) -> mediarr_core::Result<BTreeMap<i64, Vec<String>>> {
    use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

    let mut out: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for some in albums.chunks(500) {
        let found: Vec<(i64, String)> = item::Entity::find()
            .select_only()
            .column(item::Column::TitleId)
            .column(item::Column::ForeignId)
            .filter(item::Column::Kind.eq("album"))
            .filter(item::Column::TitleId.ne(title_id.unwrap_or_default()))
            .filter(item::Column::ForeignId.is_in(some.iter().map(String::as_str)))
            .into_tuple()
            .all(core.db().conn())
            .await?;
        for (holder, album) in found {
            out.entry(holder).or_default().push(album);
        }
    }
    Ok(out)
}

pub fn image_kind(kind: ImageKind) -> &'static str {
    match kind {
        ImageKind::Poster => "poster",
        ImageKind::Fanart => "fanart",
        ImageKind::Banner => "banner",
        ImageKind::Logo => "logo",
        ImageKind::Clearart => "clearart",
        ImageKind::Thumb => "thumb",
        ImageKind::Disc => "disc",
        ImageKind::Headshot => "headshot",
        ImageKind::Screenshot => "screenshot",
        ImageKind::Cover => "cover",
        ImageKind::Other => "other",
    }
}

/// A date as far as MusicBrainz knows it (`2001`, `2001-05`, `2001-05-14`) as a whole day,
/// the first of what is unknown, as upstream stores release dates.
pub fn full_date(written: Option<&str>) -> Option<String> {
    let written = written?.trim();
    let parts: Vec<&str> = written.split('-').collect();
    let year: i32 = parts.first()?.parse().ok().filter(|y| (1000..=9999).contains(y))?;
    let month: u32 = parts.get(1).and_then(|m| m.parse().ok()).filter(|m| (1..=12).contains(m)).unwrap_or(1);
    let day: u32 = parts.get(2).and_then(|d| d.parse().ok()).filter(|d| (1..=31).contains(d)).unwrap_or(1);
    NaiveDate::from_ymd_opt(year, month, day)
        .or_else(|| NaiveDate::from_ymd_opt(year, month, 1))
        .map(|d| d.format("%Y-%m-%d").to_string())
}

fn day_value(written: Option<&str>) -> Value {
    full_date(written).map(Value::String).unwrap_or(Value::Null)
}

/// The written credit of a release or track: `A & B feat. C`.
pub fn credit_text(credits: &[ArtistCredit]) -> Option<String> {
    let text: String = credits.iter().map(|c| format!("{}{}", c.name, c.join_phrase)).collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn mbid_of(ids: &BTreeMap<String, String>) -> Option<String> {
    ids.get("musicbrainz").map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty())
}

/// The pictures of an artist or album as they are stored: of each kind the best liked one of
/// the provider that comes first. The rest would only make every list of artists longer.
pub fn images_data(images: &[Image]) -> Vec<Value> {
    let score = |image: &Image| image.score.unwrap_or(0.0);
    let mut kept: Vec<&Image> = Vec::new();
    for image in images.iter().filter(|i| i.kind != ImageKind::Other) {
        match kept.iter_mut().find(|k| k.kind == image.kind) {
            Some(best) if best.source == image.source && score(image) > score(best) => *best = image,
            Some(_) => {}
            None => kept.push(image),
        }
    }
    kept.into_iter().map(|i| json!({ "kind": image_kind(i.kind), "url": i.url, "local": i.local })).collect()
}

/// The stored pictures in the data of an artist or album.
pub fn stored_images(data: &Value) -> &[Value] {
    data.get("images").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// The first stored picture of one of the kinds.
pub fn image_of<'a>(data: &'a Value, kinds: &[&str]) -> Option<&'a Value> {
    stored_images(data)
        .iter()
        .find(|i| i.get("kind").and_then(Value::as_str).is_some_and(|kind| kinds.contains(&kind)))
}

/// Upstream's `ArtistStatusType`: `continuing`, `ended`, or `deleted` once MusicBrainz no
/// longer knows the artist.
pub fn status_of(artist: &Artist) -> &'static str {
    if artist.ended || artist.end.is_some() { "ended" } else { "continuing" }
}

/// The title data of an artist: every field the descriptor declares and what the rest of
/// the application reads. What belongs to the library (the metadata profile, when it was
/// last refreshed) is kept by the caller.
pub fn title_data(artist: &Artist) -> Value {
    let ratings: serde_json::Map<String, Value> = artist
        .ratings
        .iter()
        .map(|r| (r.source.clone(), json!({ "value": r.value, "votes": r.votes })))
        .collect();
    json!({
        "mbId": mbid_of(&artist.ids),
        "artistType": artist.kind,
        "disambiguation": artist.disambiguation,
        "status": status_of(artist),
        "sortName": artist.sort_name,
        "gender": artist.gender,
        "country": artist.country,
        "area": artist.area,
        "begin": artist.begin,
        "end": artist.end,
        "genres": artist.genres,
        "ratings": ratings,
        "images": images_data(&artist.images),
        "links": artist.links.iter().map(|l| json!({ "name": l.kind, "url": l.url })).collect::<Vec<_>>(),
        "alternateTitles": artist.aliases.iter().map(|a| json!({ "title": a.title, "language": a.language })).collect::<Vec<_>>(),
        "sources": artist.sources,
    })
}

/// The identifiers an artist is linked to its providers by.
pub fn links_of(artist: &Artist) -> BTreeMap<String, String> {
    artist
        .ids
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k.clone(), v.trim().to_string()))
        .collect()
}

/// The foreign id an artist is stored under: its MusicBrainz id.
pub fn foreign_id(artist: &Artist) -> Option<String> {
    mbid_of(&artist.ids).map(|id| format!("musicbrainz:{id}"))
}

/// The MusicBrainz id of an artist of the library.
pub fn artist_mbid(title: &Title) -> Option<String> {
    title
        .links
        .get("musicbrainz")
        .cloned()
        .or_else(|| text(&title.data, "mbId"))
        .or_else(|| title.foreign_id.strip_prefix("musicbrainz:").map(str::to_string))
        .filter(|v| !v.is_empty())
}

/// The data of an album item. `any_release_ok` and the library's own fields are kept by
/// the caller on refresh.
pub fn album_data(album: &Album) -> Value {
    let ratings: serde_json::Map<String, Value> = album
        .ratings
        .iter()
        .map(|r| (r.source.clone(), json!({ "value": r.value, "votes": r.votes })))
        .collect();
    json!({
        "mbId": mbid_of(&album.ids),
        "albumType": album.kind.clone().unwrap_or_else(|| "Other".into()),
        "secondaryTypes": album.secondary_types,
        "releaseDate": day_value(album.release_date.as_deref()),
        "disambiguation": album.disambiguation,
        "overview": album.overview,
        "genres": album.genres,
        "ratings": ratings,
        "images": images_data(&album.images),
        "links": album.links.iter().map(|l| json!({ "name": l.kind, "url": l.url })).collect::<Vec<_>>(),
        "artistCredit": credit_text(&album.artists),
        "artistMbIds": album.artists.iter().filter_map(|a| mbid_of(&a.ids)).collect::<Vec<_>>(),
    })
}

/// The media formats of a release written the way upstream shows them: `2xCD`, `CD + DVD`.
pub fn format_of(release: &Release) -> String {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for medium in &release.media {
        let format = medium.format.clone().unwrap_or_else(|| "Unknown".into());
        match groups.iter_mut().find(|(f, _)| *f == format) {
            Some((_, count)) => *count += 1,
            None => groups.push((format, 1)),
        }
    }
    groups
        .into_iter()
        .map(|(format, count)| if count > 1 { format!("{count}x{format}") } else { format })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// The data of a release item.
pub fn release_data(release: &Release) -> Value {
    let mut countries: Vec<String> = release.events.iter().filter_map(|e| e.country.clone()).collect();
    if countries.is_empty() {
        countries.extend(release.country.clone());
    }
    countries.dedup();
    let duration: i64 = release.media.iter().flat_map(|m| &m.tracks).filter_map(|t| t.duration_ms).sum();
    json!({
        "mbId": mbid_of(&release.ids),
        "status": release.status,
        "country": countries.first(),
        "countries": countries,
        "format": format_of(release),
        "trackCount": release.media.iter().map(|m| m.tracks.len()).sum::<usize>(),
        "releaseDate": day_value(release.release_date.as_deref()),
        "disambiguation": release.disambiguation,
        "labels": release.labels.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "catalogNumbers": release.labels.iter().filter_map(|l| l.catalog_number.clone()).collect::<Vec<_>>(),
        "barcode": release.barcode,
        "packaging": release.packaging,
        "language": release.language,
        "duration": duration / 1000,
        "artistCredit": credit_text(&release.artists),
        "media": release.media.iter().map(|m| json!({
            "number": m.position,
            "name": m.title,
            "format": m.format.clone().unwrap_or_else(|| "Unknown".into()),
            "trackCount": m.tracks.len(),
        })).collect::<Vec<_>>(),
    })
}

/// A release's tracks in order with the absolute number each has on the release.
pub fn release_tracks(release: &Release) -> Vec<(i32, i32, &Track)> {
    let mut media: Vec<_> = release.media.iter().collect();
    media.sort_by_key(|m| m.position);
    let mut out = Vec::new();
    let mut absolute = 0;
    for medium in media {
        let mut tracks: Vec<&Track> = medium.tracks.iter().collect();
        tracks.sort_by_key(|t| t.position);
        for track in tracks {
            absolute += 1;
            out.push((absolute, medium.position.max(1), track));
        }
    }
    out
}

/// The data of a track item.
pub fn track_data(track: &Track, medium: i32, absolute: i32) -> Value {
    json!({
        "mbId": mbid_of(&track.ids),
        "recordingId": track.ids.get("recording"),
        "mediumNumber": medium,
        "trackNumber": if track.number.is_empty() { track.position.to_string() } else { track.number.clone() },
        "absoluteTrackNumber": absolute,
        "mediumPosition": track.position,
        "duration": track.duration_ms.map(|ms| ms / 1000),
        "durationMs": track.duration_ms,
        "artistCredit": credit_text(&track.artists),
        "artistMbIds": track.artists.iter().filter_map(|a| mbid_of(&a.ids)).collect::<Vec<_>>(),
    })
}

/// The foreign id of an album, a release or a track: its MusicBrainz id.
pub fn foreign_of(ids: &BTreeMap<String, String>) -> Option<String> {
    mbid_of(ids)
}

/// A track as a new item.
pub fn new_track(track: &Track, medium: i32, absolute: i32) -> NewItem {
    NewItem {
        kind: "track".into(),
        number: Some(absolute),
        name: if track.title.trim().is_empty() { format!("Track {absolute}") } else { track.title.clone() },
        foreign_id: foreign_of(&track.ids),
        data: track_data(track, medium, absolute),
        children: Vec::new(),
    }
}

/// A release as a new item, with its tracks.
pub fn new_release(release: &Release) -> NewItem {
    NewItem {
        kind: "release".into(),
        number: None,
        name: release.title.clone(),
        foreign_id: foreign_of(&release.ids),
        data: release_data(release),
        children: release_tracks(release).into_iter().map(|(n, m, t)| new_track(t, m, n)).collect(),
    }
}

/// An album as a new item, with its releases when they are known.
pub fn new_album(album: &Album, releases: &[&Release]) -> NewItem {
    let mut data = album_data(album);
    data["anyReleaseOk"] = json!(true);
    NewItem {
        kind: "album".into(),
        number: None,
        name: album.title.clone(),
        foreign_id: foreign_of(&album.ids),
        data,
        children: releases.iter().map(|r| new_release(r)).collect(),
    }
}

// ----- reading what is stored ------------------------------------------------------------------

pub fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn int(data: &Value, key: &str) -> Option<i64> {
    data.get(key).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

pub fn flag(data: &Value, key: &str) -> Option<bool> {
    data.get(key).and_then(Value::as_bool)
}

pub fn strings(data: &Value, key: &str) -> Vec<String> {
    data.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// A day or moment of the data.
pub fn moment(data: &Value, key: &str) -> Option<DateTime<Utc>> {
    let raw = text(data, key)?;
    if let Ok(full) = DateTime::parse_from_rfc3339(&raw) {
        return Some(full.with_timezone(&Utc));
    }
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

/// The albums of an artist.
pub fn albums(detail: &TitleDetail) -> Vec<&Item> {
    let mut out: Vec<&Item> = detail.items.iter().filter(|i| i.kind == "album").collect();
    out.sort_by(|a, b| {
        moment(&a.data, "releaseDate").cmp(&moment(&b.data, "releaseDate")).then(a.name.cmp(&b.name))
    });
    out
}

/// The releases of an album.
pub fn releases_of(detail: &TitleDetail, album_id: i64) -> Vec<&Item> {
    detail.items.iter().filter(|i| i.kind == "release" && i.parent_id == Some(album_id)).collect()
}

/// The tracks of a release, in order.
pub fn tracks_of(detail: &TitleDetail, release_id: i64) -> Vec<&Item> {
    let mut out: Vec<&Item> =
        detail.items.iter().filter(|i| i.kind == "track" && i.parent_id == Some(release_id)).collect();
    out.sort_by_key(|t| t.number.unwrap_or(0));
    out
}

/// The release of an album monitored in a version: the one wanted.
pub fn monitored_release(detail: &TitleDetail, album_id: i64, version_id: i64) -> Option<&Item> {
    let releases = releases_of(detail, album_id);
    releases
        .iter()
        .copied()
        .find(|r| r.monitored_in.contains(&version_id))
        .or_else(|| releases.iter().copied().max_by_key(|r| int(&r.data, "trackCount").unwrap_or(0)))
}

/// The item an item belongs to.
pub fn parent<'a>(detail: &'a TitleDetail, item: &Item) -> Option<&'a Item> {
    item.parent_id.and_then(|p| detail.items.iter().find(|i| i.id == p))
}

/// The album and release a track belongs to.
pub fn album_of_track<'a>(detail: &'a TitleDetail, track: &Item) -> Option<(&'a Item, &'a Item)> {
    let release = parent(detail, track)?;
    let album = parent(detail, release)?;
    Some((album, release))
}

/// When an album came out.
pub fn release_date(album: &Item) -> Option<DateTime<Utc>> {
    moment(&album.data, "releaseDate")
}

/// Every name releases of an artist may carry: the name and the aliases.
pub fn names_of(title: &Title) -> Vec<String> {
    let mut names = vec![title.name.clone()];
    if let Some(list) = title.data.get("alternateTitles").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|a| {
            a.as_str()
                .map(str::to_string)
                .or_else(|| a.get("title").and_then(Value::as_str).map(str::to_string))
        }));
    }
    names.sort();
    names.dedup();
    names
}

/// The artist as names are built from it.
pub fn naming_title(title: &Title) -> NamingTitle {
    NamingTitle {
        title: title.name.clone(),
        year: title.year.unwrap_or(0),
        mb_id: artist_mbid(title),
        disambiguation: text(&title.data, "disambiguation"),
        genres: strings(&title.data, "genres"),
        ..Default::default()
    }
}

/// The album of a release as names are built from it.
pub fn naming_album(album: &Item) -> NamingAlbum {
    NamingAlbum {
        title: album.name.clone(),
        album_type: text(&album.data, "albumType").unwrap_or_else(|| "Album".into()),
        genres: strings(&album.data, "genres"),
        mb_id: album.foreign_id.clone(),
        disambiguation: text(&album.data, "disambiguation"),
        release_year: release_date(album).map(|d| d.format("%Y").to_string()).and_then(|y| y.parse().ok()),
    }
}

/// The media of a release as names are built from them.
pub fn naming_media(release: &Item) -> Vec<NamingMedium> {
    release
        .data
        .get("media")
        .and_then(Value::as_array)
        .map(|media| {
            media
                .iter()
                .map(|m| NamingMedium {
                    number: int(m, "number").and_then(|n| i32::try_from(n).ok()).unwrap_or(1),
                    name: text(m, "name").unwrap_or_default(),
                    format: text(m, "format").unwrap_or_else(|| "Unknown".into()),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A track as names are built from it. Its number is the one on its own disc, as in its tags
/// (upstream's `AbsoluteTrackNumber` is the position on the medium).
pub fn naming_track(title: &Title, track: &Item) -> NamingTrack {
    NamingTrack {
        title: track.name.clone(),
        absolute_track_number: medium_position(track),
        medium_number: int(&track.data, "mediumNumber").and_then(|n| i32::try_from(n).ok()).unwrap_or(1),
        artist_name: text(&track.data, "artistCredit").or_else(|| Some(title.name.clone())),
        artist_mb_id: strings(&track.data, "artistMbIds").into_iter().next().or_else(|| artist_mbid(title)),
    }
}

/// The track number of a track on its own medium.
pub fn medium_position(track: &Item) -> i32 {
    int(&track.data, "mediumPosition")
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(track.number.unwrap_or(0))
}

/// The medium a track is on.
pub fn medium_of(track: &Item) -> i32 {
    int(&track.data, "mediumNumber").and_then(|n| i32::try_from(n).ok()).unwrap_or(1)
}

/// Seconds a track lasts, when known.
pub fn duration_of(track: &Item) -> Option<i64> {
    int(&track.data, "duration").filter(|d| *d > 0)
}
