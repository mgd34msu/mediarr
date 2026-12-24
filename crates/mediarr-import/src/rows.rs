//! Reading no more of the library than the wanted list and the calendar need. Both look at
//! every item of a media type, so they take only the columns that decide, for many titles in one
//! query, and read whole rows only for what they answer with.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Result;
use mediarr_core::entity::{item, media_file, title, title_version, version_item};
use mediarr_core::media::library::Item;
use mediarr_db::sea_orm;
use mediarr_db::sea_orm::sea_query::{Expr, ExprTrait, IntoCondition, NullOrdering, Query};
use mediarr_db::sea_orm::{
    ColumnTrait, Condition, EntityTrait, FromQueryResult, JoinType, Order, QueryFilter, QueryOrder,
    QuerySelect, RelationDef,
};
use mediarr_db::{Db, json_text};
use serde_json::{Value, json};

/// How many ids one query asks about.
pub(crate) const AT_A_TIME: usize = 500;

/// The day something comes out on and from when it is out; `None` without a date.
pub(crate) type Dates = Option<(NaiveDate, DateTime<Utc>)>;

/// A version of a title, with what a list of wanted things is sorted and searched by.
#[derive(Debug)]
pub(crate) struct Tracked {
    pub version_id: i64,
    pub profile_id: Option<i64>,
    pub title_id: i64,
    pub title: String,
    pub sort_name: String,
}

/// An item with the one above it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    pub id: i64,
    pub parent_id: Option<i64>,
}

/// What lies below the items of some titles.
#[derive(Debug, Default)]
pub(crate) struct Below {
    /// By the item above, in the order `get_title` lists them; with each, whether it is one of
    /// a kind of which one below each parent is the monitored one.
    pub children: HashMap<i64, Vec<(i64, bool)>>,
    /// Which of those kinds are monitored: the version and the item.
    pub monitored: HashSet<(i64, i64)>,
}

/// A recorded file and what it holds.
#[derive(Debug)]
pub(crate) struct Holding {
    pub id: i64,
    pub version_id: i64,
    pub item_ids: Vec<i64>,
}

/// Of a recorded file, what says which custom formats it matches.
#[derive(Debug, FromQueryResult)]
pub(crate) struct Described {
    pub id: i64,
    pub title_id: i64,
    pub version_id: i64,
    /// The folder of its version.
    pub path: String,
    pub relative_path: String,
    pub size: i64,
    pub quality: Value,
    pub languages: Value,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    pub scene_name: Option<String>,
    pub original_path: Option<String>,
    pub release_type: Option<String>,
    pub indexer_flags: Value,
}

/// Of a title, what else custom formats look at.
#[derive(Debug, Default)]
pub(crate) struct Origin {
    pub year: Option<i32>,
    /// The name of its original language.
    pub language: Option<String>,
}

fn title_of_version() -> RelationDef {
    title_version::Entity::belongs_to(title::Entity)
        .from(title_version::Column::TitleId)
        .to(title::Column::Id)
        .into()
}

/// The text a data column holds under `key`, as text also where the database takes a number for
/// a number.
fn text_of(db: &Db, column: Expr, key: &str) -> Expr {
    json_text(db.backend(), column, key).cast_as("text")
}

/// The versions of the titles of a media type, in the order of its titles, or of the titles
/// `only`, in the order they are named. `monitored` takes only those that are or are not, and
/// `without_files` only those no file is recorded for.
pub(crate) async fn versions(
    db: &Db,
    media_type: &str,
    only: Option<&[i64]>,
    monitored: Option<bool>,
    without_files: bool,
) -> Result<Vec<Tracked>> {
    let mut find = title_version::Entity::find()
        .select_only()
        .column(title_version::Column::Id)
        .column(title_version::Column::ProfileId)
        .column(title::Column::Id)
        .column(title::Column::Name)
        .column(title::Column::SortName)
        .join(JoinType::InnerJoin, title_of_version())
        .filter(title::Column::MediaType.eq(media_type))
        .order_by_asc(title::Column::SortKey)
        .order_by_asc(title::Column::Id)
        .order_by_asc(title_version::Column::Position)
        .order_by_asc(title_version::Column::Id);
    if let Some(monitored) = monitored {
        find = find.filter(title_version::Column::Monitored.eq(monitored));
    }
    if without_files {
        let files = Query::select()
            .column(media_file::Column::Id)
            .from(media_file::Entity)
            .and_where(
                Expr::col((media_file::Entity, media_file::Column::VersionId))
                    .equals((title_version::Entity, title_version::Column::Id)),
            )
            .to_owned();
        find = find.filter(Expr::not_exists(files));
    }
    let mut rows: Vec<(i64, Option<i64>, i64, String, String)> = Vec::new();
    match only {
        None => rows = find.into_tuple().all(db.conn()).await?,
        Some(only) => {
            let mut place = HashMap::new();
            for (at, id) in only.iter().enumerate() {
                place.entry(*id).or_insert(at);
            }
            let ids: Vec<i64> = place.keys().copied().collect();
            for chunk in ids.chunks(AT_A_TIME) {
                let of_these = find.clone().filter(title::Column::Id.is_in(chunk.iter().copied()));
                rows.extend(of_these.into_tuple().all(db.conn()).await?);
            }
            rows.sort_by_key(|(_, _, title_id, ..)| place.get(title_id).copied());
        }
    }
    Ok(rows
        .into_iter()
        .map(|(version_id, profile_id, title_id, title, sort_name)| Tracked {
            version_id,
            profile_id,
            title_id,
            title,
            sort_name,
        })
        .collect())
}

/// The items of one kind of some versions, per version in the order `get_title` lists them: those
/// that are monitored in a version that is, or else all the others.
pub(crate) async fn parts(
    db: &Db,
    version_ids: &[i64],
    kind: &str,
    monitored: bool,
) -> Result<HashMap<i64, Vec<Part>>> {
    let of_title: RelationDef = item::Entity::belongs_to(title_version::Entity)
        .from(item::Column::TitleId)
        .to(title_version::Column::TitleId)
        .into();
    let state: RelationDef = item::Entity::belongs_to(version_item::Entity)
        .from(item::Column::Id)
        .to(version_item::Column::ItemId)
        .on_condition(|_, state| {
            Expr::col((state, version_item::Column::VersionId))
                .equals((title_version::Entity, title_version::Column::Id))
                .into_condition()
        })
        .into();
    let (how, which) = if monitored {
        let both = Condition::all()
            .add(title_version::Column::Monitored.eq(true))
            .add(version_item::Column::Monitored.eq(true));
        (JoinType::InnerJoin, both)
    } else {
        let not_both = Condition::any()
            .add(title_version::Column::Monitored.eq(false))
            .add(version_item::Column::Monitored.eq(false))
            .add(version_item::Column::Monitored.is_null());
        (JoinType::LeftJoin, not_both)
    };
    let mut out: HashMap<i64, Vec<Part>> = HashMap::new();
    for chunk in version_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64, Option<i64>)> = item::Entity::find()
            .select_only()
            .column(title_version::Column::Id)
            .column(item::Column::Id)
            .column(item::Column::ParentId)
            .join(JoinType::InnerJoin, of_title.clone())
            .join(how, state.clone())
            .filter(title_version::Column::Id.is_in(chunk.iter().copied()))
            .filter(item::Column::Kind.eq(kind))
            .filter(which.clone())
            .order_by_asc(item::Column::ParentKey)
            .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
            .order_by_asc(item::Column::Id)
            .into_tuple()
            .all(db.conn())
            .await?;
        for (version_id, id, parent_id) in rows {
            out.entry(version_id).or_default().push(Part { id, parent_id });
        }
    }
    Ok(out)
}

/// What lies below the items of some titles. `exclusive` names the kinds of which one below each
/// parent is the monitored one, and `version_ids` the versions that is asked for.
pub(crate) async fn below_items_of(
    db: &Db,
    title_ids: &[i64],
    version_ids: &[i64],
    exclusive: &[String],
) -> Result<Below> {
    let mut out = Below::default();
    for chunk in title_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64, String)> = item::Entity::find()
            .select_only()
            .column(item::Column::Id)
            .column(item::Column::ParentId)
            .column(item::Column::Kind)
            .filter(item::Column::TitleId.is_in(chunk.iter().copied()))
            .filter(item::Column::ParentId.is_not_null())
            .order_by_asc(item::Column::ParentKey)
            .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
            .order_by_asc(item::Column::Id)
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, parent_id, kind) in rows {
            out.children.entry(parent_id).or_default().push((id, exclusive.contains(&kind)));
        }
    }
    if exclusive.is_empty() {
        return Ok(out);
    }
    let item_of_state: RelationDef = version_item::Entity::belongs_to(item::Entity)
        .from(version_item::Column::ItemId)
        .to(item::Column::Id)
        .into();
    for chunk in version_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64)> = version_item::Entity::find()
            .select_only()
            .column(version_item::Column::VersionId)
            .column(version_item::Column::ItemId)
            .join(JoinType::InnerJoin, item_of_state.clone())
            .filter(version_item::Column::VersionId.is_in(chunk.iter().copied()))
            .filter(version_item::Column::Monitored.eq(true))
            .filter(item::Column::Kind.is_in(exclusive.iter().map(String::as_str)))
            .into_tuple()
            .all(db.conn())
            .await?;
        out.monitored.extend(rows);
    }
    Ok(out)
}

/// The dates of some items, as `read` finds them in their data, which it is given with nothing
/// but the dates and the running time in it.
pub(crate) async fn item_dates(
    db: &Db,
    item_ids: &[i64],
    read: fn(&Value) -> Dates,
) -> Result<HashMap<i64, Dates>> {
    let text = |key| text_of(db, Expr::col(item::Column::Data), key);
    let mut out = HashMap::new();
    for chunk in item_ids.chunks(AT_A_TIME) {
        type Texts = (i64, Option<String>, Option<String>, Option<String>, Option<String>);
        let rows: Vec<Texts> = item::Entity::find()
            .select_only()
            .column(item::Column::Id)
            .expr_as(text("airDate"), "air_date")
            .expr_as(text("airDateUtc"), "air_date_utc")
            .expr_as(text("runtime"), "runtime")
            .expr_as(text("releaseDate"), "release_date")
            .filter(item::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, air_date, air_date_utc, runtime, release_date) in rows {
            let runtime = runtime.and_then(|minutes| minutes.parse::<i64>().ok());
            let data = json!({
                "airDate": air_date,
                "airDateUtc": air_date_utc,
                "runtime": runtime,
                "releaseDate": release_date,
            });
            out.insert(id, read(&data));
        }
    }
    Ok(out)
}

/// What says when the title of a version comes out and when that is early enough for the version:
/// of the data of the title its dates, and of the data of the version its minimum availability.
pub(crate) async fn title_dates(db: &Db, version_ids: &[i64]) -> Result<HashMap<i64, (Value, Value)>> {
    let text = |key| text_of(db, Expr::col((title::Entity, title::Column::Data)), key);
    let minimum =
        text_of(db, Expr::col((title_version::Entity, title_version::Column::Data)), "minimumAvailability");
    let mut out = HashMap::new();
    for chunk in version_ids.chunks(AT_A_TIME) {
        type Texts = (
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let rows: Vec<Texts> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::Id)
            .expr_as(minimum.clone(), "minimum_availability")
            .expr_as(text("inCinemas"), "in_cinemas")
            .expr_as(text("digitalRelease"), "digital_release")
            .expr_as(text("physicalRelease"), "physical_release")
            .expr_as(text("releaseDate"), "release_date")
            .expr_as(text("firstAired"), "first_aired")
            .join(JoinType::InnerJoin, title_of_version())
            .filter(title_version::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, minimum, in_cinemas, digital, physical, release_date, first_aired) in rows {
            let of_title = json!({
                "inCinemas": in_cinemas,
                "digitalRelease": digital,
                "physicalRelease": physical,
                "releaseDate": release_date,
                "firstAired": first_aired,
            });
            out.insert(id, (of_title, json!({ "minimumAvailability": minimum })));
        }
    }
    Ok(out)
}

/// The files of some versions with their quality: the file, its version and the quality.
pub(crate) async fn qualities(db: &Db, version_ids: &[i64]) -> Result<Vec<(i64, i64, Value)>> {
    let mut out = Vec::new();
    for chunk in version_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64, Value)> = media_file::Entity::find()
            .select_only()
            .column(media_file::Column::Id)
            .column(media_file::Column::VersionId)
            .column(media_file::Column::Quality)
            .filter(media_file::Column::VersionId.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        out.extend(rows);
    }
    Ok(out)
}

/// What says which custom formats some files match.
pub(crate) async fn described(db: &Db, file_ids: &[i64]) -> Result<Vec<Described>> {
    let version: RelationDef = media_file::Entity::belongs_to(title_version::Entity)
        .from(media_file::Column::VersionId)
        .to(title_version::Column::Id)
        .into();
    let mut out = Vec::new();
    for chunk in file_ids.chunks(AT_A_TIME) {
        let rows = media_file::Entity::find()
            .select_only()
            .columns([
                media_file::Column::Id,
                media_file::Column::TitleId,
                media_file::Column::VersionId,
                media_file::Column::RelativePath,
                media_file::Column::Size,
                media_file::Column::Quality,
                media_file::Column::Languages,
                media_file::Column::ReleaseGroup,
                media_file::Column::Edition,
                media_file::Column::SceneName,
                media_file::Column::OriginalPath,
                media_file::Column::ReleaseType,
                media_file::Column::IndexerFlags,
            ])
            .column(title_version::Column::Path)
            .join(JoinType::InnerJoin, version.clone())
            .filter(media_file::Column::Id.is_in(chunk.iter().copied()))
            .into_model::<Described>()
            .all(db.conn())
            .await?;
        out.extend(rows);
    }
    Ok(out)
}

/// The year and the original language of some titles.
pub(crate) async fn origins(db: &Db, title_ids: &[i64]) -> Result<HashMap<i64, Origin>> {
    let mut out = HashMap::new();
    for chunk in title_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, Option<i32>, Option<String>)> = title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .column(title::Column::Year)
            .expr_as(text_of(db, Expr::col(title::Column::Data), "originalLanguage"), "original_language")
            .filter(title::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        out.extend(rows.into_iter().map(|(id, year, language)| (id, Origin { year, language })));
    }
    Ok(out)
}

/// What some files hold: those of the titles or of the versions `ids`, whichever the column `of`
/// names, and by it.
pub(crate) async fn holdings(
    db: &Db,
    of: media_file::Column,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<Holding>>> {
    let mut out: HashMap<i64, Vec<Holding>> = HashMap::new();
    for chunk in ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64, i64, Value)> = media_file::Entity::find()
            .select_only()
            .column(media_file::Column::Id)
            .column(of)
            .column(media_file::Column::VersionId)
            .column(media_file::Column::ItemIds)
            .filter(of.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, of, version_id, item_ids) in rows {
            let item_ids = serde_json::from_value(item_ids).unwrap_or_default();
            out.entry(of).or_default().push(Holding { id, version_id, item_ids });
        }
    }
    Ok(out)
}

/// Whole items by their ids; those that are gone are left out.
pub(crate) async fn items(db: &Db, item_ids: &[i64]) -> Result<HashMap<i64, Item>> {
    let mut out = HashMap::new();
    for chunk in item_ids.chunks(AT_A_TIME) {
        let rows =
            item::Entity::find().filter(item::Column::Id.is_in(chunk.iter().copied())).all(db.conn()).await?;
        let states = version_item::Entity::find()
            .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
            .filter(version_item::Column::Monitored.eq(true))
            .order_by_asc(version_item::Column::VersionId)
            .all(db.conn())
            .await?;
        let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
        for state in states {
            monitored.entry(state.item_id).or_default().push(state.version_id);
        }
        out.extend(rows.into_iter().map(|row| {
            let item = Item {
                monitored_in: monitored.remove(&row.id).unwrap_or_default(),
                id: row.id,
                title_id: row.title_id,
                parent_id: row.parent_id,
                kind: row.kind,
                number: row.number,
                name: row.name,
                foreign_id: row.foreign_id,
                data: row.data,
            };
            (item.id, item)
        }));
    }
    Ok(out)
}

/// Whether the text a data column holds under `key` is at least `from` and below `to`. Dates
/// are written year first, so their text sorts as they do.
fn text_between(db: &Db, column: Expr, key: &str, from: &str, to: &str) -> Condition {
    let text = json_text(db.backend(), column, key);
    Condition::all().add(text.clone().gte(from)).add(text.lt(to))
}

/// The titles of a media type with one of the dates `keys` of their own data in the range. One
/// with several of them in it is named several times.
pub(crate) async fn titles_dated(
    db: &Db,
    media_type: &str,
    keys: &[&str],
    from: &str,
    to: &str,
) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    // One question for each date: SQLite uses no index for a question after any of several.
    for key in keys {
        let found: Vec<i64> = title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .filter(title::Column::MediaType.eq(media_type))
            .filter(text_between(db, Expr::col(title::Column::Data), key, from, to))
            .into_tuple()
            .all(db.conn())
            .await?;
        out.extend(found);
    }
    Ok(out)
}

/// The items of one kind of a media type with the date `key` in the range: the id of each and
/// of its title, per title in the order `get_title` lists them.
pub(crate) async fn items_dated(
    db: &Db,
    media_type: &str,
    kind: &str,
    key: &str,
    from: &str,
    to: &str,
) -> Result<Vec<(i64, i64)>> {
    let of_media_type = Query::select()
        .column(title::Column::Id)
        .from(title::Entity)
        .and_where(title::Column::MediaType.eq(media_type))
        .to_owned();
    Ok(item::Entity::find()
        .select_only()
        .column(item::Column::Id)
        .column(item::Column::TitleId)
        .filter(item::Column::Kind.eq(kind))
        .filter(item::Column::TitleId.in_subquery(of_media_type))
        .filter(text_between(db, Expr::col(item::Column::Data), key, from, to))
        .order_by_asc(item::Column::TitleId)
        .order_by_asc(item::Column::ParentKey)
        .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
        .order_by_asc(item::Column::Id)
        .into_tuple()
        .all(db.conn())
        .await?)
}

/// Every item below each of some items, such as the releases and tracks of an album.
pub(crate) async fn below(db: &Db, item_ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>> {
    let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
    // Each item found so far that may have children, with the one asked about.
    let mut level: HashMap<i64, i64> = item_ids.iter().map(|id| (*id, *id)).collect();
    // The kinds of a media type are a few levels deep; rows that are each other's parent
    // would lead round and round.
    for _ in 0..8 {
        if level.is_empty() {
            break;
        }
        let parents: Vec<i64> = level.keys().copied().collect();
        let mut next = HashMap::new();
        for chunk in parents.chunks(AT_A_TIME) {
            let rows: Vec<(i64, Option<i64>)> = item::Entity::find()
                .select_only()
                .column(item::Column::Id)
                .column(item::Column::ParentId)
                .filter(item::Column::ParentId.is_in(chunk.iter().copied()))
                .into_tuple()
                .all(db.conn())
                .await?;
            for (id, parent) in rows {
                if let Some(top) = parent.and_then(|parent| level.get(&parent)) {
                    out.entry(*top).or_default().push(id);
                    next.insert(id, *top);
                }
            }
        }
        level = next;
    }
    Ok(out)
}
