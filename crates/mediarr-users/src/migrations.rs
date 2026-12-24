//! Schema of the users, sessions, requests and issues, for both database engines. A migration
//! is never edited once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

use crate::permissions;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![
        Box::new(Users),
        Box::new(Requests),
        Box::new(Issues),
        Box::new(Discovery),
        Box::new(OidcSubject),
        Box::new(Accounts),
        Box::new(RuleSeriesType),
        Box::new(WatchlistRequested),
        Box::new(SearchDue),
        Box::new(OneOwner),
    ]
}

async fn index(
    m: &SchemaManager<'_>,
    name: &str,
    table: &str,
    columns: &[&str],
    unique: bool,
) -> Result<(), DbErr> {
    let mut statement = Index::create();
    statement.name(name).table(Alias::new(table));
    for column in columns {
        statement.col(Alias::new(*column));
    }
    if unique {
        statement.unique();
    }
    m.create_index(statement.to_owned()).await
}

#[derive(Debug)]
pub struct Users;

impl MigrationName for Users {
    fn name(&self) -> &str {
        "users_0001_users"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Users {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("app_user")
                .col(big_pk_auto("id"))
                .col(string_len("username", 200))
                .col(string_len("username_key", 200))
                .col(string_len_null("email", 320))
                .col(string_len_null("email_key", 320))
                .col(string_len_null("display_name", 200))
                .col(string_len_null("avatar", 1000))
                .col(string_len("user_type", 20))
                .col(text_null("password_hash"))
                .col(string_len_null("plex_id", 100))
                .col(string_len_null("plex_username", 200))
                .col(text_null("plex_token"))
                .col(string_len_null("media_server_kind", 20))
                .col(string_len_null("media_server_user_id", 100))
                .col(string_len_null("media_server_username", 200))
                .col(big_integer("permissions"))
                .col(boolean("is_owner"))
                .col(boolean("disabled"))
                .col(json_binary("settings"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .col(timestamp_with_time_zone_null("last_login_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ux_app_user_username", "app_user", &["username_key"], true).await?;
        index(m, "ix_app_user_email", "app_user", &["email_key"], false).await?;
        index(m, "ix_app_user_plex", "app_user", &["plex_id"], false).await?;
        index(m, "ix_app_user_media_server", "app_user", &["media_server_user_id"], false).await?;
        m.create_table(
            Table::create()
                .table("user_session")
                .col(string_len("id", 64).primary_key())
                .col(big_integer("user_id"))
                .col(string_len("method", 20))
                .col(string_len_null("user_agent", 300))
                .col(string_len_null("address", 100))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("last_seen_at"))
                .col(timestamp_with_time_zone("expires_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_user_session_user", "user_session", &["user_id"], false).await?;
        m.create_table(
            Table::create()
                .table("user_api_key")
                .col(big_pk_auto("id"))
                .col(big_integer("user_id"))
                .col(string_len("name", 200))
                .col(string_len("prefix", 20))
                .col(string_len("key_hash", 64))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone_null("last_used_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ux_user_api_key_hash", "user_api_key", &["key_hash"], true).await?;
        index(m, "ix_user_api_key_user", "user_api_key", &["user_id"], false).await
    }
}

#[derive(Debug)]
pub struct Requests;

impl MigrationName for Requests {
    fn name(&self) -> &str {
        "users_0002_requests"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Requests {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("media_request")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(string_len("source", 40))
                .col(string_len("foreign_id", 190))
                .col(json_binary("ids"))
                .col(string_len("title", 500))
                .col(integer_null("year"))
                .col(string_len_null("poster", 1500))
                .col(string_len_null("backdrop", 1500))
                .col(string_len("status", 30))
                .col(string_len("version_name", 100))
                .col(boolean("is_4k"))
                .col(boolean("whole"))
                .col(big_integer("requested_by"))
                .col(big_integer_null("modified_by"))
                .col(text_null("decline_reason"))
                .col(big_integer_null("profile_id"))
                .col(big_integer_null("root_folder_id"))
                .col(json_binary("tags"))
                .col(big_integer_null("title_id"))
                .col(big_integer_null("version_id"))
                .col(boolean("auto_requested"))
                .col(text_null("note"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_media_request_title", "media_request", &["media_type", "foreign_id"], false).await?;
        index(m, "ix_media_request_user", "media_request", &["requested_by"], false).await?;
        index(m, "ix_media_request_status", "media_request", &["status"], false).await?;
        index(m, "ix_media_request_created", "media_request", &["created_at"], false).await?;
        m.create_table(
            Table::create()
                .table("media_request_item")
                .col(big_pk_auto("id"))
                .col(big_integer("request_id"))
                .col(string_len("kind", 20))
                .col(integer_null("number"))
                .col(string_len_null("foreign_id", 190))
                .col(string_len("name", 500))
                .col(integer("expected"))
                .col(string_len("status", 30))
                .to_owned(),
        )
        .await?;
        index(m, "ix_media_request_item_request", "media_request_item", &["request_id"], false).await?;
        m.create_table(
            Table::create()
                .table("request_blocklist")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(string_len("source", 40))
                .col(string_len("foreign_id", 190))
                .col(string_len("title", 500))
                .col(big_integer_null("user_id"))
                .col(text_null("reason"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(
            m,
            "ux_request_blocklist_title",
            "request_blocklist",
            &["media_type", "source", "foreign_id"],
            true,
        )
        .await?;
        m.create_table(
            Table::create()
                .table("request_rule")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("media_type", 40))
                .col(string_len_null("version_name", 100))
                .col(json_binary("users"))
                .col(json_binary("genres"))
                .col(json_binary("languages"))
                .col(json_binary("keywords"))
                .col(big_integer_null("profile_id"))
                .col(big_integer_null("root_folder_id"))
                .col(json_binary("tags"))
                .col(boolean("auto_approve"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("user_watchlist")
                .col(big_pk_auto("id"))
                .col(big_integer("user_id"))
                .col(string_len("media_type", 40))
                .col(string_len("source", 40))
                .col(string_len("foreign_id", 190))
                .col(string_len("title", 500))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(
            m,
            "ux_user_watchlist_entry",
            "user_watchlist",
            &["user_id", "media_type", "source", "foreign_id"],
            true,
        )
        .await
    }
}

#[derive(Debug)]
pub struct Issues;

impl MigrationName for Issues {
    fn name(&self) -> &str {
        "users_0003_issues"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Issues {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("media_issue")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(string_len("source", 40))
                .col(string_len("foreign_id", 190))
                .col(string_len("title", 500))
                .col(string_len_null("poster", 1500))
                .col(string_len("issue_type", 20))
                .col(string_len("status", 20))
                .col(integer_null("season"))
                .col(integer_null("episode"))
                .col(boolean("is_4k"))
                .col(big_integer("created_by"))
                .col(big_integer_null("modified_by"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_media_issue_title", "media_issue", &["media_type", "foreign_id"], false).await?;
        index(m, "ix_media_issue_status", "media_issue", &["status"], false).await?;
        m.create_table(
            Table::create()
                .table("media_issue_comment")
                .col(big_pk_auto("id"))
                .col(big_integer("issue_id"))
                .col(big_integer("user_id"))
                .col(text("message"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_media_issue_comment_issue", "media_issue_comment", &["issue_id"], false).await
    }
}

#[derive(Debug)]
pub struct Discovery;

impl MigrationName for Discovery {
    fn name(&self) -> &str {
        "users_0004_discover_sliders"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Discovery {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("discover_slider")
                .col(big_pk_auto("id"))
                .col(string_len("kind", 40))
                .col(boolean("builtin"))
                .col(boolean("enabled"))
                .col(integer("position"))
                .col(string_len_null("title", 200))
                .col(string_len_null("data", 500))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await
    }
}

/// The OpenID Connect account a user signs in with.
#[derive(Debug)]
pub struct OidcSubject;

impl MigrationName for OidcSubject {
    fn name(&self) -> &str {
        "users_0005_oidc_subject"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for OidcSubject {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("app_user").add_column(string_len_null("oidc_subject", 800)).to_owned(),
        )
        .await?;
        index(m, "ix_app_user_oidc_subject", "app_user", &["oidc_subject"], false).await
    }
}

/// Password resets by email, blocklist entries made from blocklisted keywords, and statuses
/// set by hand.
#[derive(Debug)]
pub struct Accounts;

impl MigrationName for Accounts {
    fn name(&self) -> &str {
        "users_0006_accounts_and_media_marks"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Accounts {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("user_password_reset")
                .col(big_pk_auto("id"))
                .col(big_integer("user_id"))
                .col(string_len("token_digest", 128))
                .col(timestamp_with_time_zone("expires_at"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ux_user_password_reset_token", "user_password_reset", &["token_digest"], true).await?;
        index(m, "ix_user_password_reset_user", "user_password_reset", &["user_id"], false).await?;
        m.alter_table(
            Table::alter().table("request_blocklist").add_column(big_integer_null("keyword_id")).to_owned(),
        )
        .await?;
        index(m, "ix_request_blocklist_keyword", "request_blocklist", &["keyword_id"], false).await?;
        m.create_table(
            Table::create()
                .table("media_status_mark")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 40))
                .col(string_len("source", 40))
                .col(string_len("foreign_id", 200))
                .col(boolean("is_4k"))
                .col(string_len("status", 40))
                .col(string_len("title", 500))
                .col(big_integer_null("user_id"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(
            m,
            "ux_media_status_mark_title",
            "media_status_mark",
            &["media_type", "source", "foreign_id", "is_4k"],
            true,
        )
        .await
    }
}

/// The series type a request rule gives.
#[derive(Debug)]
pub struct RuleSeriesType;

impl MigrationName for RuleSeriesType {
    fn name(&self) -> &str {
        "users_0007_rule_series_type"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for RuleSeriesType {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("request_rule").add_column(string_len_null("series_type", 20)).to_owned(),
        )
        .await
    }
}

/// Which titles of a watchlist were asked for already.
#[derive(Debug)]
pub struct WatchlistRequested;

impl MigrationName for WatchlistRequested {
    fn name(&self) -> &str {
        "users_0008_watchlist_requested"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for WatchlistRequested {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("user_watchlist")
                .add_column(timestamp_with_time_zone_null("requested_at"))
                .to_owned(),
        )
        .await
    }
}

/// Which requested albums wait for their tracks before they are searched for.
#[derive(Debug)]
pub struct SearchDue;

impl MigrationName for SearchDue {
    fn name(&self) -> &str {
        "users_0009_search_due"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for SearchDue {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("media_request_item")
                .add_column(boolean("search_due").default(false))
                .to_owned(),
        )
        .await
    }
}

/// At most one owner, also when two processes that share the database are set up at once.
#[derive(Debug)]
pub struct OneOwner;

impl MigrationName for OneOwner {
    fn name(&self) -> &str {
        "users_0010_one_owner"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for OneOwner {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // The first stays the owner and the others become administrators, as the housekeeping
        // leaves them.
        let first = Query::select()
            .expr(Expr::col("id").min())
            .from("app_user")
            .and_where(Expr::col("is_owner").eq(true))
            .to_owned();
        m.get_connection()
            .execute(
                Query::update()
                    .table("app_user")
                    .value("is_owner", false)
                    .value("permissions", permissions::ADMIN)
                    .and_where(Expr::col("is_owner").eq(true))
                    .and_where(Expr::col("id").not_in_subquery(first)),
            )
            .await?;
        m.create_index(
            Index::create()
                .name("ux_app_user_owner")
                .table("app_user")
                .col("is_owner")
                .unique()
                .and_where(Expr::col("is_owner").eq(true))
                .to_owned(),
        )
        .await
    }
}
