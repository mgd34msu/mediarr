//! Schema of the media server tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Servers), Box::new(Watches), Box::new(WatchSyncedAt), Box::new(Copies), Box::new(Children)]
}

#[derive(Debug)]
pub struct Servers;

impl MigrationName for Servers {
    fn name(&self) -> &str {
        "mediaservers_0001_servers"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Servers {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("media_server")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("kind", 20))
                .col(string_len("host", 255))
                .col(integer("port"))
                .col(boolean("use_ssl"))
                .col(string_len("url_base", 200))
                .col(text("token"))
                .col(string_len_null("external_url", 500))
                .col(boolean("enabled"))
                .col(boolean("sync_watch_status"))
                .col(boolean("scan_on_import"))
                .col(string_len_null("server_id", 200))
                .col(string_len_null("server_name", 200))
                .col(string_len_null("version", 100))
                .col(string_len_null("admin_user_id", 100))
                .col(timestamp_with_time_zone_null("last_sync_at"))
                .col(text_null("last_error"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("media_server_library")
                .col(big_pk_auto("id"))
                .col(big_integer("server_id"))
                .col(string_len("key", 200))
                .col(string_len("name", 300))
                .col(string_len("kind", 20))
                .col(boolean("enabled"))
                .col(json_binary("locations"))
                .col(big_integer("item_count"))
                .col(timestamp_with_time_zone_null("last_scan_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_media_server_library_key")
                .table("media_server_library")
                .col("server_id")
                .col("key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("media_server_item")
                .col(big_pk_auto("id"))
                .col(big_integer("server_id"))
                .col(string_len("library_key", 200))
                .col(string_len("external_id", 200))
                .col(string_len_null("parent_external_id", 200))
                .col(string_len("kind", 20))
                .col(string_len("title", 500))
                .col(integer_null("year"))
                .col(string_len_null("tmdb_id", 40))
                .col(string_len_null("tvdb_id", 40))
                .col(string_len_null("imdb_id", 40))
                .col(string_len_null("musicbrainz_id", 64))
                .col(integer_null("season_number"))
                .col(integer("child_count"))
                .col(integer("viewed_child_count"))
                .col(boolean("is_4k"))
                .col(integer("play_count"))
                .col(timestamp_with_time_zone_null("last_played_at"))
                .col(timestamp_with_time_zone_null("added_at"))
                .col(timestamp_with_time_zone("synced_at"))
                .to_owned(),
        )
        .await?;
        for (name, column) in [
            ("ix_media_server_item_tmdb", "tmdb_id"),
            ("ix_media_server_item_tvdb", "tvdb_id"),
            ("ix_media_server_item_imdb", "imdb_id"),
            ("ix_media_server_item_mbid", "musicbrainz_id"),
            ("ix_media_server_item_parent", "parent_external_id"),
        ] {
            m.create_index(Index::create().name(name).table("media_server_item").col(column).to_owned())
                .await?;
        }
        m.create_index(
            Index::create()
                .name("ix_media_server_item_library")
                .table("media_server_item")
                .col("server_id")
                .col("library_key")
                .to_owned(),
        )
        .await
    }
}

/// What each account of a server watched, for maintenance rules that go by who watched what.
#[derive(Debug)]
pub struct Watches;

impl MigrationName for Watches {
    fn name(&self) -> &str {
        "mediaservers_0002_watches"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Watches {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("media_server_account")
                .col(big_pk_auto("id"))
                .col(big_integer("server_id"))
                .col(string_len("external_id", 200))
                .col(string_len("name", 300))
                .col(timestamp_with_time_zone("synced_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_media_server_account_external")
                .table("media_server_account")
                .col("server_id")
                .col("external_id")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("media_server_watch")
                .col(big_pk_auto("id"))
                .col(big_integer("server_id"))
                .col(string_len("account_id", 200))
                .col(string_len("item_external_id", 200))
                .col(integer("plays"))
                .col(integer("watched_children"))
                .col(timestamp_with_time_zone_null("last_played_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_media_server_watch_item")
                .table("media_server_watch")
                .col("server_id")
                .col("item_external_id")
                .to_owned(),
        )
        .await
    }
}

/// When the watch history of a server was last read. Empty until it was, so that a history
/// nobody could read is not taken for one in which nothing was played.
#[derive(Debug)]
pub struct WatchSyncedAt;

impl MigrationName for WatchSyncedAt {
    fn name(&self) -> &str {
        "mediaservers_0003_watch_synced_at"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for WatchSyncedAt {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("media_server")
                .add_column(timestamp_with_time_zone_null("watch_synced_at"))
                .to_owned(),
        )
        .await
    }
}

/// In which forms a title is there: not in 4K, in 4K, or both; and how many episodes of a
/// season or series are there in each.
#[derive(Debug)]
pub struct Copies;

impl MigrationName for Copies {
    fn name(&self) -> &str {
        "mediaservers_0004_copies"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Copies {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for column in [
            boolean("has_standard").default(true),
            integer("standard_count").default(0),
            integer("four_k_count").default(0),
        ] {
            m.alter_table(Table::alter().table("media_server_item").add_column(column).to_owned()).await?;
        }
        // Until a server is read again, what was known stands for both forms as it did: a film
        // with a copy in 4K has no other, and the episodes of a series count in either form.
        let conn = m.get_connection();
        conn.execute(
            Query::update()
                .table("media_server_item")
                .value("has_standard", false)
                .and_where(Expr::col("is_4k").eq(true))
                .and_where(Expr::col("kind").eq("movie")),
        )
        .await?;
        conn.execute(
            Query::update()
                .table("media_server_item")
                .value("standard_count", Expr::col("child_count"))
                .and_where(Expr::col("kind").is_in(["show", "season"])),
        )
        .await?;
        conn.execute(
            Query::update()
                .table("media_server_item")
                .value("four_k_count", Expr::col("child_count"))
                .and_where(Expr::col("is_4k").eq(true))
                .and_where(Expr::col("kind").is_in(["show", "season"])),
        )
        .await?;
        // A library that was never read is read whole by the next sync, a few minutes from now.
        conn.execute(
            Query::update()
                .table("media_server_library")
                .value("last_scan_at", Option::<chrono::DateTime<chrono::Utc>>::None),
        )
        .await?;
        Ok(())
    }
}

/// What lies below an entry of a server (the seasons of a series, the albums of an artist) is
/// asked for by the server and the entry. The index for that held the entry alone, and SQLite
/// took the one of the libraries instead: it read all entries of the server for each question.
#[derive(Debug)]
pub struct Children;

impl MigrationName for Children {
    fn name(&self) -> &str {
        "mediaservers_0005_children"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Children {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create()
                .name("ix_media_server_item_children")
                .table("media_server_item")
                .col("server_id")
                .col("parent_external_id")
                .to_owned(),
        )
        .await?;
        m.drop_index(Index::drop().name("ix_media_server_item_parent").table("media_server_item").to_owned())
            .await
    }
}
