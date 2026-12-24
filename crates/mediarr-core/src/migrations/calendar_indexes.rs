//! What comes out in a week is looked up by the dates in the data of titles and items. Without
//! these the calendar reads the data of the whole library, down to the last episode.

use mediarr_db::index_json_text;
use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;

migration!(CalendarIndexes, "core_0016_calendar_indexes");
#[async_trait::async_trait]
impl MigrationTrait for CalendarIndexes {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for (name, key) in [("ix_item_air_date", "airDate"), ("ix_item_release_date", "releaseDate")] {
            index_json_text(m, name, "item", "kind", "data", key).await?;
        }
        for (name, key) in [
            ("ix_title_in_cinemas", "inCinemas"),
            ("ix_title_digital_release", "digitalRelease"),
            ("ix_title_physical_release", "physicalRelease"),
        ] {
            index_json_text(m, name, "title", "media_type", "data", key).await?;
        }
        Ok(())
    }
}
