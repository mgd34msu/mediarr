//! The table of the metadata writers.

pub mod consumer {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "metadata_consumer")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// Which writer: `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata`, `WdtvMetadata`.
        pub implementation: String,
        pub enabled: bool,
        /// Complete settings.
        pub settings: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
