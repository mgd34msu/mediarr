//! Titles that import lists are not to add (upstream `ImportListExclusion`): kept by the
//! identifiers the title has at metadata providers, so that a list that knows the title under
//! another provider's identifier is still held back.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::paging::{Page, Paging};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::ExprTrait;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, Order, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde_json::Value;

use crate::entity::exclusion;
use crate::error::{Error, Result};
use crate::model::ALBUM_TITLE;
use crate::store::links_of;

/// The event resource of exclusions.
pub const RESOURCE: &str = "importListExclusion";

const TITLE_MAX: usize = 500;
const LINK_MAX: usize = 190;

/// An exclusion, as the API gives it out.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListExclusionResource)]
pub struct ExclusionView {
    pub id: i64,
    pub media_type: String,
    /// The title's identifiers at metadata providers, by provider (`tmdb`, `imdb`, `tvdb`).
    pub links: BTreeMap<String, String>,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    pub created_at: DateTime<Utc>,
}

/// An exclusion as it is added or changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListExclusionInput)]
pub struct ExclusionInput {
    pub media_type: String,
    /// At least one identifier, by provider.
    pub links: BTreeMap<String, String>,
    pub title: String,
    #[serde(default)]
    #[schema(required = false)]
    pub year: Option<i32>,
}

impl From<exclusion::Model> for ExclusionView {
    fn from(row: exclusion::Model) -> Self {
        Self {
            id: row.id,
            media_type: row.media_type,
            links: links_of(&row.links).into_iter().collect(),
            title: row.title,
            year: row.year,
            created_at: row.created_at,
        }
    }
}

/// How the exclusions are listed.
#[derive(Debug, Clone, Default)]
pub struct ExclusionQuery {
    pub media_type: Option<String>,
    pub search: Option<String>,
    /// `title`, `year` or `createdAt`; `title` when left out.
    pub sort_by: Option<String>,
    pub descending: bool,
}

/// The identifiers of every exclusion of a media type, to ask about many titles at once.
#[derive(Debug, Clone, Default)]
pub struct ExclusionSet(std::collections::HashSet<(String, String)>);

impl ExclusionSet {
    /// Whether any of the identifiers is one of an exclusion.
    pub fn contains(&self, links: &BTreeMap<String, String>) -> bool {
        links
            .iter()
            .any(|(source, value)| excludes(source) && self.0.contains(&(source.clone(), value.clone())))
    }
}

/// Whether a link can keep a title out. The name of an album cannot: albums of different
/// artists share one.
fn excludes(source: &str) -> bool {
    source != ALBUM_TITLE
}

#[derive(Debug, Clone)]
pub struct Exclusions {
    db: Db,
    events: EventBus,
}

/// A checked input, as stored.
struct Checked {
    media_type: String,
    links: BTreeMap<String, String>,
    title: String,
    year: Option<i32>,
}

fn check(input: &ExclusionInput) -> Result<Checked> {
    let title = mediarr_core::text::required("the title of an exclusion", &input.title, TITLE_MAX)?;
    let mut links = BTreeMap::new();
    for (source, value) in &input.links {
        let (source, value) = (source.trim().to_ascii_lowercase(), value.trim());
        if source.is_empty() || value.is_empty() {
            continue;
        }
        if value.chars().count() > LINK_MAX || value.contains(['\n', '\r']) {
            return Err(Error::invalid(format!("the {source} identifier is not one a provider gives")));
        }
        links.insert(source, value.to_string());
    }
    if links.is_empty() {
        return Err(Error::invalid(
            "an exclusion needs at least one identifier of the title (for example tmdb)",
        ));
    }
    if input.year.is_some_and(|y| !(0..=9999).contains(&y)) {
        return Err(Error::invalid("the year of an exclusion is a four digit year"));
    }
    Ok(Checked {
        media_type: input.media_type.trim().to_string(),
        links,
        title,
        year: input.year.filter(|y| *y > 0),
    })
}

fn shares(row: &exclusion::Model, media_type: &str, links: &BTreeMap<String, String>) -> bool {
    row.media_type == media_type && {
        let own = links_of(&row.links);
        links.iter().any(|(source, value)| excludes(source) && own.get(source).is_some_and(|v| v == value))
    }
}

impl Exclusions {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    /// Whether any of the identifiers is one of an exclusion of the media type.
    pub async fn is_excluded(&self, media_type: &str, links: &BTreeMap<String, String>) -> Result<bool> {
        Ok(self.rows(Some(media_type)).await?.iter().any(|row| shares(row, media_type, links)))
    }

    pub async fn set(&self, media_type: &str) -> Result<ExclusionSet> {
        Ok(ExclusionSet(
            self.rows(Some(media_type))
                .await?
                .iter()
                .flat_map(|row| links_of(&row.links).into_iter())
                .collect(),
        ))
    }

    async fn rows(&self, media_type: Option<&str>) -> Result<Vec<exclusion::Model>> {
        let mut find = exclusion::Entity::find().order_by_asc(exclusion::Column::Id);
        if let Some(media_type) = media_type {
            find = find.filter(exclusion::Column::MediaType.eq(media_type));
        }
        Ok(find.all(self.db.conn()).await?)
    }

    pub async fn all(&self, media_type: Option<&str>) -> Result<Vec<ExclusionView>> {
        Ok(self.rows(media_type).await?.into_iter().map(Into::into).collect())
    }

    pub async fn page(&self, paging: Paging, query: &ExclusionQuery) -> Result<Page<ExclusionView>> {
        let mut find = exclusion::Entity::find();
        if let Some(media_type) = &query.media_type {
            find = find.filter(exclusion::Column::MediaType.eq(media_type.as_str()));
        }
        if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", search.to_lowercase().replace('%', "\\%").replace('_', "\\_"));
            find = find.filter(
                mediarr_db::sea_orm::sea_query::Expr::expr(mediarr_db::sea_orm::sea_query::Func::lower(
                    mediarr_db::sea_orm::sea_query::Expr::col(exclusion::Column::Title),
                ))
                .like(mediarr_db::sea_orm::sea_query::LikeExpr::new(pattern).escape('\\')),
            );
        }
        let order = if query.descending { Order::Desc } else { Order::Asc };
        let column = match query.sort_by.as_deref() {
            Some("year") => exclusion::Column::Year,
            Some("createdAt") => exclusion::Column::CreatedAt,
            _ => exclusion::Column::Title,
        };
        let total = find.clone().count(self.db.conn()).await?;
        let rows = find
            .order_by(column, order)
            .order_by_asc(exclusion::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db.conn())
            .await?;
        Ok(paging.page_of(total, rows.into_iter().map(Into::into).collect()))
    }

    pub async fn get(&self, id: i64) -> Result<ExclusionView> {
        exclusion::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(Into::into)
            .ok_or_else(|| Error::not_found(format!("exclusion {id}")))
    }

    /// Adds an exclusion. A title that is excluded already (one of its identifiers is) is
    /// not added twice: the exclusion that is there is returned.
    pub async fn add(&self, input: ExclusionInput) -> Result<ExclusionView> {
        Ok(self.add_many(vec![input]).await?.remove(0))
    }

    pub async fn add_many(&self, inputs: Vec<ExclusionInput>) -> Result<Vec<ExclusionView>> {
        self.events.allow_change()?;
        let checked = inputs.iter().map(check).collect::<Result<Vec<_>>>()?;
        let now = mediarr_db::now();
        let (views, created) = self
            .db
            .write(|txn| {
                let checked: Vec<_> = checked
                    .iter()
                    .map(|c| (c.media_type.clone(), c.links.clone(), c.title.clone(), c.year))
                    .collect();
                async move {
                    let mut known = exclusion::Entity::find().all(&*txn).await?;
                    let mut views = Vec::new();
                    let mut created = Vec::new();
                    for (media_type, links, title, year) in checked {
                        if let Some(same) = known.iter().find(|row| shares(row, &media_type, &links)) {
                            views.push(ExclusionView::from(same.clone()));
                            continue;
                        }
                        let row = exclusion::ActiveModel {
                            media_type: Set(media_type),
                            links: Set(serde_json::to_value(&links).unwrap_or(Value::Null)),
                            title: Set(title),
                            year: Set(year),
                            created_at: Set(now),
                            ..Default::default()
                        }
                        .insert(&*txn)
                        .await?;
                        known.push(row.clone());
                        created.push(ExclusionView::from(row.clone()));
                        views.push(ExclusionView::from(row));
                    }
                    Ok::<_, Error>((views, created))
                }
            })
            .await?;
        for view in &created {
            self.events.publish(RESOURCE, Action::Created, Some(view.id), view);
        }
        Ok(views)
    }

    pub async fn update(&self, id: i64, input: ExclusionInput) -> Result<ExclusionView> {
        self.events.allow_change()?;
        let checked = check(&input)?;
        let row = exclusion::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("exclusion {id}")))?;
        let others = self.rows(Some(&checked.media_type)).await?;
        if others.iter().any(|other| other.id != id && shares(other, &checked.media_type, &checked.links)) {
            return Err(Error::Conflict(format!("{} is excluded already", checked.title)));
        }
        let mut active: exclusion::ActiveModel = row.into();
        active.media_type = Set(checked.media_type);
        active.links = Set(serde_json::to_value(&checked.links).unwrap_or(Value::Null));
        active.title = Set(checked.title);
        active.year = Set(checked.year);
        let view = ExclusionView::from(active.update(self.db.conn()).await?);
        self.events.publish(RESOURCE, Action::Updated, Some(id), &view);
        Ok(view)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        let gone = exclusion::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        if gone.rows_affected == 0 {
            return Err(Error::not_found(format!("exclusion {id}")));
        }
        self.events.deleted(RESOURCE, id);
        Ok(())
    }

    /// Removes several; ids that do not exist are passed over. Says how many went.
    pub async fn delete_many(&self, ids: &[i64]) -> Result<u64> {
        self.events.allow_change()?;
        let mut removed = 0;
        for chunk in ids.chunks(500) {
            let found: Vec<i64> = exclusion::Entity::find()
                .filter(exclusion::Column::Id.is_in(chunk.iter().copied()))
                .all(self.db.conn())
                .await?
                .into_iter()
                .map(|row| row.id)
                .collect();
            if found.is_empty() {
                continue;
            }
            removed += exclusion::Entity::delete_many()
                .filter(exclusion::Column::Id.is_in(found.iter().copied()))
                .exec(self.db.conn())
                .await?
                .rows_affected;
            for id in found {
                self.events.deleted(RESOURCE, id);
            }
        }
        Ok(removed)
    }
}
