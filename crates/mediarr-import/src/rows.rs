//! Reading no more of the library than the wanted list and the calendar need. Both look at
//! every item of a media type, so they take only the columns that decide, for many titles in one
//! query, and read whole rows only for what they answer with.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Result;
use mediarr_core::entity::{item, media_file, title, version_item};
use mediarr_core::media::library::{Item, Title};
use mediarr_db::sea_orm::sea_query::extension::postgres::PgExpr;
use mediarr_db::sea_orm::sea_query::extension::sqlite::SqliteExpr;
use mediarr_db::sea_orm::sea_query::{Expr, ExprTrait, NullOrdering, Query};
use mediarr_db::sea_orm::{ColumnTrait, Condition, EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect};
use mediarr_db::{Backend, Db};
use serde_json::Value;

/// How many ids one query asks about.
pub(crate) const AT_A_TIME: usize = 500;

/// The day something comes out on and from when it is out; `None` without a date.
pub(crate) type Dates = Option<(NaiveDate, DateTime<Utc>)>;

/// Of an item, what says whether it is wanted.
#[derive(Debug)]
pub(crate) struct Node {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub kind: String,
    /// The versions it is monitored in.
    pub monitored_in: Vec<i64>,
    pub dates: Dates,
}

/// A recorded file and what it holds.
#[derive(Debug)]
pub(crate) struct Holding {
    pub id: i64,
    pub version_id: i64,
    pub item_ids: Vec<i64>,
}

/// The items of some titles, per title in the order `get_title` lists them; of one kind only
/// when `kind` names it. `dates` reads the dates out of the data of an item.
pub(crate) async fn nodes(
    db: &Db,
    titles: &[&Title],
    kind: Option<&str>,
    dates: fn(&Value) -> Dates,
) -> Result<HashMap<i64, Vec<Node>>> {
    let title_ids: Vec<i64> = titles.iter().map(|title| title.id).collect();
    let version_ids: Vec<i64> = titles.iter().flat_map(|t| t.versions.iter().map(|v| v.id)).collect();
    let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
    for chunk in version_ids.chunks(AT_A_TIME) {
        let states: Vec<(i64, i64)> = version_item::Entity::find()
            .select_only()
            .column(version_item::Column::ItemId)
            .column(version_item::Column::VersionId)
            .filter(version_item::Column::VersionId.is_in(chunk.iter().copied()))
            .filter(version_item::Column::Monitored.eq(true))
            .order_by_asc(version_item::Column::VersionId)
            .into_tuple()
            .all(db.conn())
            .await?;
        for (item_id, version_id) in states {
            monitored.entry(item_id).or_default().push(version_id);
        }
    }
    let mut out: HashMap<i64, Vec<Node>> = HashMap::new();
    for chunk in title_ids.chunks(AT_A_TIME) {
        let mut find = item::Entity::find()
            .select_only()
            .column(item::Column::Id)
            .column(item::Column::TitleId)
            .column(item::Column::ParentId)
            .column(item::Column::Kind)
            .column(item::Column::Data)
            .filter(item::Column::TitleId.is_in(chunk.iter().copied()));
        if let Some(kind) = kind {
            find = find.filter(item::Column::Kind.eq(kind));
        }
        let rows: Vec<(i64, i64, Option<i64>, String, Value)> = find
            .order_by_asc(item::Column::ParentKey)
            .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
            .order_by_asc(item::Column::Id)
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, title_id, parent_id, kind, data) in rows {
            out.entry(title_id).or_default().push(Node {
                id,
                parent_id,
                kind,
                monitored_in: monitored.remove(&id).unwrap_or_default(),
                dates: dates(&data),
            });
        }
    }
    Ok(out)
}

/// What the files of some titles hold, per title.
pub(crate) async fn holdings(db: &Db, title_ids: &[i64]) -> Result<HashMap<i64, Vec<Holding>>> {
    let mut out: HashMap<i64, Vec<Holding>> = HashMap::new();
    for chunk in title_ids.chunks(AT_A_TIME) {
        let rows: Vec<(i64, i64, i64, Value)> = media_file::Entity::find()
            .select_only()
            .column(media_file::Column::Id)
            .column(media_file::Column::TitleId)
            .column(media_file::Column::VersionId)
            .column(media_file::Column::ItemIds)
            .filter(media_file::Column::TitleId.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        for (id, title_id, version_id, item_ids) in rows {
            let item_ids = serde_json::from_value(item_ids).unwrap_or_default();
            out.entry(title_id).or_default().push(Holding { id, version_id, item_ids });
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
    let text = match db.backend() {
        Backend::Postgres => PgExpr::cast_json_field(column, key),
        Backend::Sqlite => SqliteExpr::cast_json_field(column, key),
    };
    Condition::all().add(text.clone().gte(from)).add(text.lt(to))
}

/// The titles of a media type with one of the dates `keys` of their own data in the range.
pub(crate) async fn titles_dated(
    db: &Db,
    media_type: &str,
    keys: &[&str],
    from: &str,
    to: &str,
) -> Result<Vec<i64>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let dated = keys.iter().fold(Condition::any(), |any, key| {
        any.add(text_between(db, Expr::col(title::Column::Data), key, from, to))
    });
    Ok(title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .filter(title::Column::MediaType.eq(media_type))
        .filter(dated)
        .into_tuple()
        .all(db.conn())
        .await?)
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
