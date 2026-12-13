//! The library: titles, the items they consist of, and the versions tracked of each title.
//!
//! A title can be tracked in several versions at once, for example a 1080p copy and a 4K copy
//! of the same movie. Each version has its own profile, folder and monitored state, and each
//! item of the title (a season, an episode, a track) is monitored per version.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Expr, Func, LikeExpr};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait, ModelTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};

use super::MediaRegistry;
use crate::entity::{item, root_folder, title, title_version, version_item};
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};
use crate::tags::Tags;

/// Resource kind under which titles carry tags.
pub const TAG_KIND: &str = "title";

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewTitle {
    pub media_type: String,
    pub foreign_id: String,
    pub name: String,
    #[serde(default)]
    pub sort_name: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
    #[serde(default)]
    pub items: Vec<NewItem>,
    pub versions: Vec<NewVersion>,
    #[serde(default)]
    pub tags: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewItem {
    pub kind: String,
    #[serde(default)]
    pub number: Option<i32>,
    pub name: String,
    #[serde(default)]
    pub foreign_id: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
    // Items nest; the description names the type again here instead of unfolding it forever.
    #[schema(no_recursion)]
    #[serde(default)]
    pub children: Vec<NewItem>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewVersion {
    pub name: String,
    pub root_folder_id: i64,
    /// Folder name inside the root folder. Derived from the title when left out.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionChange {
    #[serde(default)]
    pub name: Option<String>,
    /// Left out: the profile stays as it is. Null clears it. (`Some(None)` clears the profile.)
    #[schema(value_type = Option<i64>)]
    #[serde(default, with = "double_option")]
    pub profile_id: Option<Option<i64>>,
    #[serde(default)]
    pub monitored: Option<bool>,
}

/// Distinguishes a field that is absent from one that is present and null.
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<Option<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: i64,
    pub title_id: i64,
    pub name: String,
    pub position: i32,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    pub path: String,
    pub monitored: bool,
    pub added_at: DateTime<Utc>,
}

impl From<title_version::Model> for Version {
    fn from(m: title_version::Model) -> Self {
        Version {
            id: m.id,
            title_id: m.title_id,
            name: m.name,
            position: m.position,
            profile_id: m.profile_id,
            root_folder_id: m.root_folder_id,
            path: m.path,
            monitored: m.monitored,
            added_at: m.added_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Title {
    pub id: i64,
    pub media_type: String,
    pub foreign_id: String,
    pub name: String,
    pub sort_name: String,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub data: serde_json::Value,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub tags: Vec<i64>,
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: i64,
    pub title_id: i64,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub parent_id: Option<i64>,
    pub kind: String,
    #[schema(required = true)]
    pub number: Option<i32>,
    pub name: String,
    #[schema(required = true)]
    pub foreign_id: Option<String>,
    pub data: serde_json::Value,
    /// Ids of the versions in which this item is monitored.
    pub monitored_in: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetail {
    #[serde(flatten)]
    pub title: Title,
    pub items: Vec<Item>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SortBy {
    #[default]
    Name,
    Added,
    Year,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Page to return, counted from 1.
    pub page: u64,
    /// Titles per page, at most 1000.
    pub page_size: u64,
    #[param(inline)]
    pub sort_by: SortBy,
    pub descending: bool,
    /// Case-insensitive text the name must contain.
    // An address has no way to say null: the parameter is given or it is not.
    #[param(value_type = String, required = false)]
    pub search: Option<String>,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50, sort_by: SortBy::Name, descending: false, search: None }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<T>,
}

// Written out rather than derived: the derive would copy the whole description of `T` into
// every kind of page, where this names it. A page of titles is described as `Page_Title`.
impl<T: utoipa::ToSchema> utoipa::PartialSchema for Page<T> {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ArrayBuilder, ObjectBuilder, Ref};

        let count = <u64 as utoipa::PartialSchema>::schema;
        ObjectBuilder::new()
            .description(Some("One page of a longer list."))
            .property("page", count())
            .required("page")
            .property("pageSize", count())
            .required("pageSize")
            .property("total", count())
            .required("total")
            .property("records", ArrayBuilder::new().items(Ref::from_schema_name(T::name())))
            .required("records")
            .into()
    }
}

impl<T: utoipa::ToSchema> utoipa::ToSchema for Page<T> {
    fn name() -> std::borrow::Cow<'static, str> {
        format!("Page_{}", T::name()).into()
    }

    fn schemas(schemas: &mut Vec<(String, utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>)>) {
        schemas.push((T::name().into_owned(), T::schema()));
        T::schemas(schemas);
    }
}

/// The name a title is sorted by: lower case, without a leading article.
pub fn sort_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article)
            && !rest.trim().is_empty()
        {
            return rest.trim().to_string();
        }
    }
    lower
}

/// A folder name that is valid on every supported filesystem.
pub fn clean_folder_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            ':' => out.push_str(" -"),
            '/' | '\\' => out.push('+'),
            '*' | '?' | '"' | '<' | '>' | '|' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() { "Unnamed".to_string() } else { trimmed }
}

fn check_folder(folder: &str) -> Result<()> {
    let bad = folder.is_empty()
        || folder == "."
        || folder == ".."
        || folder.contains(['/', '\\', '\0'])
        || folder != folder.trim()
        || folder.chars().count() > 255;
    if bad {
        return Err(Error::invalid(format!(
            "{folder:?} is not a usable folder name: it must be a single folder, not a path"
        )));
    }
    Ok(())
}

fn join(root: &str, folder: &str) -> String {
    let sep = if root.contains('\\') && !root.contains('/') { '\\' } else { '/' };
    format!("{}{sep}{folder}", root.trim_end_matches(['/', '\\']))
}

#[derive(Debug, Clone)]
pub struct Library {
    db: Db,
    events: EventBus,
    tags: Tags,
    registry: MediaRegistry,
}

impl Library {
    pub fn new(db: Db, events: EventBus, tags: Tags, registry: MediaRegistry) -> Self {
        Self { db, events, tags, registry }
    }

    pub fn registry(&self) -> &MediaRegistry {
        &self.registry
    }

    /// Adds a title with its items and at least one version.
    pub async fn add_title(&self, new: NewTitle) -> Result<TitleDetail> {
        let descriptor = self.registry.require(&new.media_type)?.clone();
        let name = new.name.trim();
        if name.is_empty() {
            return Err(Error::invalid("a title needs a name"));
        }
        let foreign_id = new.foreign_id.trim();
        if foreign_id.is_empty() || foreign_id.len() > 190 {
            return Err(Error::invalid("a title needs the id it has at its metadata source"));
        }
        if new.versions.is_empty() {
            return Err(Error::invalid("a title needs at least one version to track"));
        }
        check_items(&descriptor, &new.items, 0)?;

        let txn = self.db.begin().await?;
        let outcome = self.store_title(&txn, &descriptor, &new, name, foreign_id).await;
        let row = mediarr_db::settle(txn, outcome).await?;
        let detail = self.get_title(row.id).await?;
        self.events.publish("title", Action::Created, Some(row.id), &detail.title);
        Ok(detail)
    }

    async fn store_title(
        &self,
        txn: &DatabaseTransaction,
        descriptor: &super::MediaTypeDescriptor,
        new: &NewTitle,
        name: &str,
        foreign_id: &str,
    ) -> Result<title::Model> {
        let now = mediarr_db::now();
        let row = title::ActiveModel {
            media_type: Set(descriptor.id.clone()),
            foreign_id: Set(foreign_id.to_string()),
            name: Set(name.to_string()),
            sort_name: Set(new
                .sort_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .unwrap_or_else(|| sort_name(name))),
            year: Set(new.year),
            overview: Set(new.overview.clone().filter(|o| !o.trim().is_empty())),
            data: Set(object_or_empty(new.data.clone())),
            added_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(txn)
        .await
        .map_err(unique_as_conflict(|| {
            format!("{name} is already in the {} library", descriptor.plural.to_lowercase())
        }))?;

        let mut item_ids = Vec::new();
        insert_items(txn, row.id, None, &new.items, &mut item_ids).await?;
        for (position, version) in new.versions.iter().enumerate() {
            let created = self.insert_version(txn, &row, version, position as i32).await?;
            insert_version_items(txn, created.id, &item_ids, created.monitored).await?;
        }
        crate::tags::replace_links(txn, TAG_KIND, row.id, &new.tags).await?;
        Ok(row)
    }

    async fn insert_version(
        &self,
        txn: &DatabaseTransaction,
        title: &title::Model,
        new: &NewVersion,
        position: i32,
    ) -> Result<title_version::Model> {
        let name = new.name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Error::invalid("a version needs a name of at most 100 characters"));
        }
        let root = root_folder::Entity::find_by_id(new.root_folder_id)
            .one(txn)
            .await?
            .ok_or_else(|| Error::invalid(format!("root folder {} does not exist", new.root_folder_id)))?;
        if root.media_type != title.media_type {
            return Err(Error::invalid(format!(
                "root folder {} belongs to {}, not to {}",
                root.path, root.media_type, title.media_type
            )));
        }
        let folder = match new.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            Some(folder) => folder.to_string(),
            None => {
                let base = match title.year {
                    Some(year) => format!("{} ({year})", title.name),
                    None => title.name.clone(),
                };
                // Later versions in the same root folder get their own folder.
                if position == 0 {
                    clean_folder_name(&base)
                } else {
                    clean_folder_name(&format!("{base} [{name}]"))
                }
            }
        };
        check_folder(&folder)?;
        let path = join(&root.path, &folder);
        let row = title_version::ActiveModel {
            title_id: Set(title.id),
            name: Set(name.to_string()),
            name_key: Set(name.to_lowercase()),
            position: Set(position),
            profile_id: Set(new.profile_id),
            root_folder_id: Set(Some(root.id)),
            path: Set(path.clone()),
            monitored: Set(new.monitored),
            added_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .map_err(unique_as_conflict(|| {
            format!(
                "{} already has a version named {name}, or the folder {path} is used by another version",
                title.name
            )
        }))?;
        Ok(row)
    }

    /// Adds another tracked version to a title. Every item starts in the version's monitored state.
    pub async fn add_version(&self, title_id: i64, new: NewVersion) -> Result<Version> {
        let txn = self.db.begin().await?;
        let outcome = self.store_version(&txn, title_id, &new).await;
        let version = Version::from(mediarr_db::settle(txn, outcome).await?);
        self.announce(title_id).await?;
        Ok(version)
    }

    async fn store_version(
        &self,
        txn: &DatabaseTransaction,
        title_id: i64,
        new: &NewVersion,
    ) -> Result<title_version::Model> {
        let title = find_title(txn, title_id).await?;
        let position = title_version::Entity::find()
            .filter(title_version::Column::TitleId.eq(title_id))
            .order_by_desc(title_version::Column::Position)
            .one(txn)
            .await?
            .map(|v| v.position + 1)
            .unwrap_or(0);
        let created = self.insert_version(txn, &title, new, position).await?;
        let items: Vec<i64> = item::Entity::find()
            .filter(item::Column::TitleId.eq(title_id))
            .all(txn)
            .await?
            .into_iter()
            .map(|i| i.id)
            .collect();
        insert_version_items(txn, created.id, &items, created.monitored).await?;
        touch(txn, title_id).await?;
        Ok(created)
    }

    pub async fn update_version(&self, version_id: i64, change: VersionChange) -> Result<Version> {
        let existing = find_version(self.db.conn(), version_id).await?;
        let title_id = existing.title_id;
        let mut active: title_version::ActiveModel = existing.into();
        if let Some(name) = change.name.as_deref() {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 100 {
                return Err(Error::invalid("a version needs a name of at most 100 characters"));
            }
            active.name = Set(name.to_string());
            active.name_key = Set(name.to_lowercase());
        }
        if let Some(profile_id) = change.profile_id {
            active.profile_id = Set(profile_id);
        }
        if let Some(monitored) = change.monitored {
            active.monitored = Set(monitored);
        }
        let row = active
            .update(self.db.conn())
            .await
            .map_err(unique_as_conflict(|| "the title already has a version with that name".to_string()))?;
        touch(self.db.conn(), title_id).await?;
        self.announce(title_id).await?;
        Ok(Version::from(row))
    }

    /// Stops tracking a version. The last version of a title cannot be removed; delete the
    /// title instead.
    pub async fn delete_version(&self, version_id: i64) -> Result<()> {
        let txn = self.db.begin().await?;
        let outcome = remove_version(&txn, version_id).await;
        let title_id = mediarr_db::settle(txn, outcome).await?;
        self.announce(title_id).await
    }

    /// Sets whether items are monitored in one version. With `with_descendants`, everything
    /// below each item follows.
    pub async fn set_items_monitored(
        &self,
        version_id: i64,
        item_ids: &[i64],
        monitored: bool,
        with_descendants: bool,
    ) -> Result<()> {
        let txn = self.db.begin().await?;
        let outcome = store_monitored(&txn, version_id, item_ids, monitored, with_descendants).await;
        let title_id = mediarr_db::settle(txn, outcome).await?;
        self.announce(title_id).await
    }

    /// Adds items to a title, below `parent_id` or directly below the title. They start in
    /// each version's own monitored state.
    pub async fn add_items(
        &self,
        title_id: i64,
        parent_id: Option<i64>,
        items: Vec<NewItem>,
    ) -> Result<Vec<i64>> {
        let txn = self.db.begin().await?;
        let outcome = self.store_items(&txn, title_id, parent_id, &items).await;
        let ids = mediarr_db::settle(txn, outcome).await?;
        self.announce(title_id).await?;
        Ok(ids)
    }

    async fn store_items(
        &self,
        txn: &DatabaseTransaction,
        title_id: i64,
        parent_id: Option<i64>,
        items: &[NewItem],
    ) -> Result<Vec<i64>> {
        let title = find_title(txn, title_id).await?;
        let descriptor = self.registry.require(&title.media_type)?.clone();
        let depth = match parent_id {
            None => 0,
            Some(parent_id) => {
                let parent = item::Entity::find_by_id(parent_id)
                    .one(txn)
                    .await?
                    .filter(|p| p.title_id == title_id)
                    .ok_or_else(|| {
                        Error::invalid(format!("item {parent_id} does not belong to this title"))
                    })?;
                descriptor.item_kinds.iter().position(|k| k.id == parent.kind).map(|p| p + 1).ok_or_else(
                    || Error::Internal(format!("item {parent_id} has the unknown kind {}", parent.kind)),
                )?
            }
        };
        check_items(&descriptor, items, depth)?;
        let mut ids = Vec::new();
        insert_items(txn, title_id, parent_id, items, &mut ids).await?;
        let versions = title_version::Entity::find()
            .filter(title_version::Column::TitleId.eq(title_id))
            .all(txn)
            .await?;
        for version in versions {
            insert_version_items(txn, version.id, &ids, version.monitored).await?;
        }
        touch(txn, title_id).await?;
        Ok(ids)
    }

    pub async fn set_tags(&self, title_id: i64, tags: &[i64]) -> Result<()> {
        find_title(self.db.conn(), title_id).await?;
        self.tags.set_for(TAG_KIND, title_id, tags).await?;
        self.announce(title_id).await
    }

    pub async fn delete_title(&self, title_id: i64) -> Result<()> {
        let txn = self.db.begin().await?;
        let outcome = remove_title(&txn, title_id).await;
        mediarr_db::settle(txn, outcome).await?;
        self.events.deleted("title", title_id);
        Ok(())
    }

    pub async fn get_title(&self, title_id: i64) -> Result<TitleDetail> {
        let conn = self.db.conn();
        let row = find_title(conn, title_id).await?;
        let title = self
            .hydrate(vec![row])
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("title {title_id}")))?;
        let items = item::Entity::find()
            .filter(item::Column::TitleId.eq(title_id))
            .order_by_asc(item::Column::ParentId)
            .order_by_asc(item::Column::Number)
            .order_by_asc(item::Column::Id)
            .all(conn)
            .await?;
        let version_ids: Vec<i64> = title.versions.iter().map(|v| v.id).collect();
        let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
        if !version_ids.is_empty() {
            let states = version_item::Entity::find()
                .filter(version_item::Column::VersionId.is_in(version_ids))
                .filter(version_item::Column::Monitored.eq(true))
                .order_by_asc(version_item::Column::VersionId)
                .all(conn)
                .await?;
            for state in states {
                monitored.entry(state.item_id).or_default().push(state.version_id);
            }
        }
        let items = items
            .into_iter()
            .map(|i| Item {
                monitored_in: monitored.remove(&i.id).unwrap_or_default(),
                id: i.id,
                title_id: i.title_id,
                parent_id: i.parent_id,
                kind: i.kind,
                number: i.number,
                name: i.name,
                foreign_id: i.foreign_id,
                data: i.data,
            })
            .collect();
        Ok(TitleDetail { title, items })
    }

    /// One page of a media type's titles.
    pub async fn list(&self, media_type: &str, query: &ListQuery) -> Result<Page<Title>> {
        let descriptor = self.registry.require(media_type)?;
        let page_size = query.page_size.clamp(1, 1000);
        let page = query.page.max(1);
        let mut find = title::Entity::find().filter(title::Column::MediaType.eq(descriptor.id.clone()));
        if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            // Brought in here only: its methods have the names of ordinary ones on numbers.
            use mediarr_db::sea_orm::sea_query::ExprTrait as _;
            let containing = |text: &str| {
                let needle = text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                LikeExpr::new(format!("%{needle}%")).escape('\\')
            };
            let folded = search.to_lowercase();
            // The name is what is searched. It is compared in three ways because no single one
            // ignores case everywhere: sort_name is stored in lower case, which ignores case in
            // every alphabet on every database but lacks a leading article ("the matrix" must
            // still find The Matrix); the database's own lower case of the name knows the
            // article but, on SQLite, only the unaccented letters; and the name as it is finds
            // whatever was typed exactly as it is written.
            find = find.filter(
                Condition::any()
                    .add(title::Column::SortName.like(containing(&folded)))
                    .add(Expr::expr(Func::lower(Expr::col(title::Column::Name))).like(containing(&folded)))
                    .add(title::Column::Name.like(containing(search))),
            );
        }
        let column = match query.sort_by {
            SortBy::Name => title::Column::SortName,
            SortBy::Added => title::Column::AddedAt,
            SortBy::Year => title::Column::Year,
        };
        find = if query.descending { find.order_by_desc(column) } else { find.order_by_asc(column) };
        find = find.order_by_asc(title::Column::Id);
        let total = find.clone().count(self.db.conn()).await?;
        let rows = find.offset((page - 1) * page_size).limit(page_size).all(self.db.conn()).await?;
        Ok(Page { page, page_size, total, records: self.hydrate(rows).await? })
    }

    /// How many titles each media type has.
    pub async fn counts(&self) -> Result<BTreeMap<String, u64>> {
        let mut out = BTreeMap::new();
        for descriptor in self.registry.descriptors() {
            let n = title::Entity::find()
                .filter(title::Column::MediaType.eq(descriptor.id.clone()))
                .count(self.db.conn())
                .await?;
            out.insert(descriptor.id, n);
        }
        Ok(out)
    }

    /// Paths of every tracked version, for telling which folders of a root folder are in use.
    pub async fn version_paths(&self) -> Result<Vec<String>> {
        let rows = title_version::Entity::find().all(self.db.conn()).await?;
        Ok(rows.into_iter().map(|v| v.path).collect())
    }

    async fn hydrate(&self, rows: Vec<title::Model>) -> Result<Vec<Title>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let mut versions: HashMap<i64, Vec<Version>> = HashMap::new();
        for chunk in ids.chunks(500) {
            let found = title_version::Entity::find()
                .filter(title_version::Column::TitleId.is_in(chunk.iter().copied()))
                .order_by_asc(title_version::Column::Position)
                .order_by_asc(title_version::Column::Id)
                .all(self.db.conn())
                .await?;
            for v in found {
                versions.entry(v.title_id).or_default().push(Version::from(v));
            }
        }
        let mut tags = self.tags.of_many(TAG_KIND, &ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Title {
                tags: tags.remove(&row.id).unwrap_or_default(),
                versions: versions.remove(&row.id).unwrap_or_default(),
                id: row.id,
                media_type: row.media_type,
                foreign_id: row.foreign_id,
                name: row.name,
                sort_name: row.sort_name,
                year: row.year,
                overview: row.overview,
                data: row.data,
                added_at: row.added_at,
                updated_at: row.updated_at,
            });
        }
        Ok(out)
    }

    async fn announce(&self, title_id: i64) -> Result<()> {
        let row = find_title(self.db.conn(), title_id).await?;
        if let Some(title) = self.hydrate(vec![row]).await?.pop() {
            self.events.publish("title", Action::Updated, Some(title_id), &title);
        }
        Ok(())
    }
}

fn object_or_empty(value: serde_json::Value) -> serde_json::Value {
    if value.is_null() { serde_json::json!({}) } else { value }
}

/// Every item must be of the kind its depth calls for.
fn check_items(descriptor: &super::MediaTypeDescriptor, items: &[NewItem], depth: usize) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let Some(expected) = descriptor.kind_at(depth) else {
        return Err(Error::invalid(match depth {
            0 => format!("{} have no items below the title", descriptor.plural),
            _ => {
                format!("{} have no items below a {}", descriptor.plural, descriptor.item_kinds[depth - 1].id)
            }
        }));
    };
    for item in items {
        if item.kind != expected.id {
            return Err(Error::invalid(format!("expected a {} here, found a {}", expected.id, item.kind)));
        }
        if item.name.trim().is_empty() && item.number.is_none() {
            return Err(Error::invalid(format!("a {} needs a name or a number", expected.id)));
        }
        check_items(descriptor, &item.children, depth + 1)?;
    }
    Ok(())
}

async fn insert_items(
    txn: &DatabaseTransaction,
    title_id: i64,
    parent_id: Option<i64>,
    items: &[NewItem],
    ids: &mut Vec<i64>,
) -> Result<()> {
    for new in items {
        let row = item::ActiveModel {
            title_id: Set(title_id),
            parent_id: Set(parent_id),
            kind: Set(new.kind.clone()),
            number: Set(new.number),
            name: Set(new.name.trim().to_string()),
            foreign_id: Set(new.foreign_id.clone()),
            data: Set(object_or_empty(new.data.clone())),
            ..Default::default()
        }
        .insert(txn)
        .await?;
        ids.push(row.id);
        Box::pin(insert_items(txn, title_id, Some(row.id), &new.children, ids)).await?;
    }
    Ok(())
}

async fn insert_version_items(
    txn: &DatabaseTransaction,
    version_id: i64,
    item_ids: &[i64],
    monitored: bool,
) -> Result<()> {
    for chunk in item_ids.chunks(500) {
        let rows = chunk.iter().map(|item_id| version_item::ActiveModel {
            version_id: Set(version_id),
            item_id: Set(*item_id),
            monitored: Set(monitored),
        });
        version_item::Entity::insert_many(rows).exec_without_returning(txn).await?;
    }
    Ok(())
}

async fn remove_title(txn: &DatabaseTransaction, title_id: i64) -> Result<()> {
    let existing = find_title(txn, title_id).await?;
    existing.delete(txn).await?;
    crate::tags::replace_links(txn, TAG_KIND, title_id, &[]).await
}

async fn remove_version(txn: &DatabaseTransaction, version_id: i64) -> Result<i64> {
    let existing = find_version(txn, version_id).await?;
    let title_id = existing.title_id;
    let count =
        title_version::Entity::find().filter(title_version::Column::TitleId.eq(title_id)).count(txn).await?;
    if count <= 1 {
        return Err(Error::conflict(
            "this is the title's only version; delete the title to stop tracking it",
        ));
    }
    existing.delete(txn).await?;
    touch(txn, title_id).await?;
    Ok(title_id)
}

async fn store_monitored(
    txn: &DatabaseTransaction,
    version_id: i64,
    item_ids: &[i64],
    monitored: bool,
    with_descendants: bool,
) -> Result<i64> {
    let version = find_version(txn, version_id).await?;
    let all = item::Entity::find().filter(item::Column::TitleId.eq(version.title_id)).all(txn).await?;
    let mut targets: Vec<i64> = Vec::new();
    for id in item_ids {
        if !all.iter().any(|i| i.id == *id) {
            return Err(Error::invalid(format!("item {id} does not belong to this title")));
        }
        targets.push(*id);
    }
    if with_descendants {
        let mut frontier = targets.clone();
        while !frontier.is_empty() {
            let children: Vec<i64> = all
                .iter()
                .filter(|i| i.parent_id.is_some_and(|p| frontier.contains(&p)))
                .map(|i| i.id)
                .collect();
            targets.extend(children.iter().copied());
            frontier = children;
        }
    }
    targets.sort_unstable();
    targets.dedup();
    for chunk in targets.chunks(500) {
        version_item::Entity::update_many()
            .col_expr(version_item::Column::Monitored, monitored.into())
            .filter(version_item::Column::VersionId.eq(version_id))
            .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
    }
    touch(txn, version.title_id).await?;
    Ok(version.title_id)
}

async fn find_title<C: ConnectionTrait>(conn: &C, id: i64) -> Result<title::Model> {
    title::Entity::find_by_id(id).one(conn).await?.ok_or_else(|| Error::not_found(format!("title {id}")))
}

async fn find_version<C: ConnectionTrait>(conn: &C, id: i64) -> Result<title_version::Model> {
    title_version::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or_else(|| Error::not_found(format!("version {id}")))
}

async fn touch<C: ConnectionTrait>(conn: &C, title_id: i64) -> Result<()> {
    title::Entity::update_many()
        .col_expr(title::Column::UpdatedAt, mediarr_db::now().into())
        .filter(title::Column::Id.eq(title_id))
        .exec(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_names_drop_a_leading_article_only() {
        assert_eq!(sort_name("The Matrix"), "matrix");
        assert_eq!(sort_name("A Quiet Place"), "quiet place");
        assert_eq!(sort_name("An Education"), "education");
        assert_eq!(sort_name("Them!"), "them!");
        assert_eq!(sort_name("The "), "the");
        assert_eq!(sort_name("  Andor "), "andor");
    }

    #[test]
    fn folder_names_are_valid_everywhere() {
        assert_eq!(clean_folder_name("Mission: Impossible (1996)"), "Mission - Impossible (1996)");
        assert_eq!(clean_folder_name("Face/Off"), "Face+Off");
        assert_eq!(clean_folder_name("What If...?"), "What If");
        assert_eq!(clean_folder_name("  a   b\t"), "a b");
        assert_eq!(clean_folder_name("<>|*?\""), "Unnamed");
        assert_eq!(clean_folder_name("..."), "Unnamed");
    }

    #[test]
    fn a_folder_is_one_name_not_a_path() {
        for bad in ["", ".", "..", "a/b", "a\\b", " lead", "trail ", "nul\0"] {
            assert!(check_folder(bad).is_err(), "{bad:?}");
        }
        check_folder("The Matrix (1999)").unwrap();
        assert_eq!(join("/media/movies/", "X"), "/media/movies/X");
        assert_eq!(join("D:\\Movies", "X"), "D:\\Movies\\X");
    }
}
