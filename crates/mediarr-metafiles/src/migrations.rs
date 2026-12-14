//! Schema of the metadata writers, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use serde_json::json;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Consumers), Box::new(PlexConsumer)]
}

/// The Plex writer, which writes the `.plexmatch` of a series; off until the user turns it on.
#[derive(Debug)]
pub struct PlexConsumer;

impl MigrationName for PlexConsumer {
    fn name(&self) -> &str {
        "metafiles_0002_plex_consumer"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for PlexConsumer {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let insert = Query::insert()
            .into_table("metadata_consumer")
            .columns(["implementation", "enabled", "settings"])
            .values_panic([
                "PlexMetadata".into(),
                false.into(),
                json!({ "seriesPlexMatchFile": true, "episodeMappings": false }).into(),
            ])
            .to_owned();
        m.exec_stmt(insert).await?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Consumers;

impl MigrationName for Consumers {
    fn name(&self) -> &str {
        "metafiles_0001_consumers"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Consumers {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("metadata_consumer")
                .col(big_pk_auto("id"))
                .col(string_len("implementation", 60))
                .col(boolean("enabled"))
                .col(json_binary("settings"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_metadata_consumer_implementation")
                .table("metadata_consumer")
                .col("implementation")
                .unique()
                .to_owned(),
        )
        .await?;
        // The four writers upstream ships, all off until the user turns them on, with the
        // settings they start with.
        let seeds = [
            (
                "XbmcMetadata",
                json!({
                    "movieMetadata": true,
                    "useMovieNfo": false,
                    "movieMetadataLanguage": "en",
                    "movieMetadataUrl": false,
                    "addCollectionName": true,
                    "movieImages": true
                }),
            ),
            ("MediaBrowserMetadata", json!({ "movieMetadata": true })),
            ("RoksboxMetadata", json!({ "movieMetadata": true, "movieImages": true })),
            ("WdtvMetadata", json!({ "movieMetadata": true, "movieImages": true })),
        ];
        for (implementation, settings) in seeds {
            let insert = Query::insert()
                .into_table("metadata_consumer")
                .columns(["implementation", "enabled", "settings"])
                .values_panic([implementation.into(), false.into(), settings.into()])
                .to_owned();
            m.exec_stmt(insert).await?;
        }
        Ok(())
    }
}
