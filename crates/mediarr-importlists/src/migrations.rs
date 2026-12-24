//! Schema of the import list tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![
        Box::new(Lists),
        Box::new(Items),
        Box::new(Exclusions),
        Box::new(ItemParts),
        Box::new(WholeLists),
        Box::new(AskedAlbums),
        Box::new(AskedWithout),
    ]
}

/// Which metadata providers had no key when the others did not know a title.
#[derive(Debug)]
pub struct AskedWithout;

impl MigrationName for AskedWithout {
    fn name(&self) -> &str {
        "importlists_0007_asked_without"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for AskedWithout {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("import_list_item").add_column(json_binary_null("asked_without")).to_owned(),
        )
        .await
    }
}

/// The albums of the library that lists have had their say about.
#[derive(Debug)]
pub struct AskedAlbums;

impl MigrationName for AskedAlbums {
    fn name(&self) -> &str {
        "importlists_0006_asked_albums"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for AskedAlbums {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create().table("import_list_album").col(big_integer("item_id").primary_key()).to_owned(),
        )
        .await
    }
}

/// Whether what is stored for a list is all the list holds, and which of its titles the
/// metadata providers do not know.
#[derive(Debug)]
pub struct WholeLists;

impl MigrationName for WholeLists {
    fn name(&self) -> &str {
        "importlists_0005_whole_lists"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for WholeLists {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("import_list_status").add_column(text_null("incomplete")).to_owned(),
        )
        .await?;
        m.alter_table(
            Table::alter()
                .table("import_list_item")
                .add_column(timestamp_with_time_zone_null("asked_at"))
                .to_owned(),
        )
        .await?;
        // What is stored until now can lack titles without saying so: every list counts as
        // not read yet. The errors kept can name the address that was asked, with its key.
        m.exec_stmt(
            Query::update()
                .table("import_list_status")
                .value("last_sync", Expr::null())
                .value("last_error", Expr::null())
                .to_owned(),
        )
        .await?;
        // Artists can be stored under the id of another who has an album of the same name,
        // and what is stored is where a later reading takes the ids from.
        m.exec_stmt(
            Query::delete()
                .from_table("import_list_item")
                .and_where(Expr::col("media_type").eq("artist"))
                .to_owned(),
        )
        .await
    }
}

/// What a list says of the monitoring of a title's parts (another Sonarr's seasons).
#[derive(Debug)]
pub struct ItemParts;

impl MigrationName for ItemParts {
    fn name(&self) -> &str {
        "importlists_0004_item_parts"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for ItemParts {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("import_list_item").add_column(json_binary_null("parts")).to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Lists;

impl MigrationName for Lists {
    fn name(&self) -> &str {
        "importlists_0001_lists"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Lists {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("import_list")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(string_len("name", 200))
                .col(string_len("name_key", 200))
                .col(string_len("implementation", 60))
                .col(boolean("enabled"))
                .col(boolean("enable_auto"))
                .col(string_len("monitor", 40))
                .col(boolean("search_on_add"))
                .col(big_integer_null("root_folder_id"))
                .col(big_integer_null("profile_id"))
                .col(json_binary("version_data"))
                .col(integer("list_order"))
                .col(json_binary("settings"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_import_list_name_key")
                .table("import_list")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("import_list_status")
                .col(big_integer("list_id").primary_key())
                .col(timestamp_with_time_zone_null("initial_failure"))
                .col(timestamp_with_time_zone_null("most_recent_failure"))
                .col(integer("escalation_level"))
                .col(timestamp_with_time_zone_null("disabled_till"))
                .col(text_null("last_error"))
                .col(timestamp_with_time_zone_null("last_sync"))
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Items;

impl MigrationName for Items {
    fn name(&self) -> &str {
        "importlists_0002_items"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Items {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("import_list_item")
                .col(big_pk_auto("id"))
                .col(big_integer("list_id"))
                .col(string_len("media_type", 40))
                .col(json_binary("links"))
                .col(text("title"))
                .col(integer_null("year"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_import_list_item_list")
                .table("import_list_item")
                .col("list_id")
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Exclusions;

impl MigrationName for Exclusions {
    fn name(&self) -> &str {
        "importlists_0003_exclusions"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Exclusions {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("import_list_exclusion")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(json_binary("links"))
                .col(text("title"))
                .col(integer_null("year"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_import_list_exclusion_media")
                .table("import_list_exclusion")
                .col("media_type")
                .to_owned(),
        )
        .await
    }
}
