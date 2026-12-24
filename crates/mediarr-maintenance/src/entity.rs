//! Tables of the maintenance rules.

/// A rule: what it looks for, what it leaves alone, and what it does.
pub mod rule {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "maintenance_rule")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// `stalled` or `cleanup`.
        pub kind: String,
        pub enabled: bool,
        pub dry_run: bool,
        pub interval_minutes: i64,
        /// The rest of the rule: conditions, filters, exclusions, actions.
        pub definition: Json,
        pub last_run_at: Option<DateTimeUtc>,
        pub next_run_at: Option<DateTimeUtc>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One run of a rule: a dry run's report, or a real run's history.
pub mod run {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "maintenance_run")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub rule_id: i64,
        pub rule_name: String,
        pub kind: String,
        pub dry_run: bool,
        /// `scheduled` or `manual`.
        pub trigger: String,
        pub started_at: DateTimeUtc,
        pub finished_at: DateTimeUtc,
        /// `completed`, `failed` or `refused`.
        pub status: String,
        pub matched: i32,
        pub acted: i32,
        pub failed: i32,
        pub waiting: i32,
        pub excluded: i32,
        #[sea_orm(column_type = "Text")]
        pub message: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One thing a run found: a title or a download, why, and what was done to it.
pub mod run_item {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "maintenance_run_item")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub run_id: i64,
        /// `title` or `download`.
        pub subject: String,
        pub subject_key: String,
        pub title_id: Option<i64>,
        pub name: String,
        pub reasons: Json,
        pub outcome: String,
        pub actions: Json,
        #[sea_orm(column_type = "Text", nullable)]
        pub note: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Since when something has matched a rule, for its grace period, and whether the rule has
/// dealt with it.
pub mod candidate {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "maintenance_candidate")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub rule_id: i64,
        pub subject_key: String,
        pub first_matched_at: DateTimeUtc,
        pub last_matched_at: DateTimeUtc,
        /// When every action of the rule was done to it. None while that is still to come.
        pub acted_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How a download in the queue has been doing, sampled over time.
pub mod download_watch {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "maintenance_download_watch")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub client_id: i64,
        pub download_id: String,
        pub first_seen_at: DateTimeUtc,
        pub sampled_at: DateTimeUtc,
        /// The samples, oldest first: `[{at, left, seeds, peers, metadata}]`.
        pub samples: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
