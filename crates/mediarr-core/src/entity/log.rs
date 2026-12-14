use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// One log record kept in the database for the log viewer.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "log")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub time: DateTimeUtc,
    /// 0 trace, 1 debug, 2 info, 3 warn, 4 error; a number so "at least this level" is a range.
    pub level: i16,
    /// Where the record came from: the module path of the code that reported it.
    pub logger: String,
    #[sea_orm(column_type = "Text")]
    pub message: String,
    /// The event's named values as a JSON object.
    pub fields: Json,
    /// Logger and message in lower case; text search reads this column, so it ignores case the
    /// same way on every database.
    #[sea_orm(column_type = "Text")]
    pub search: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
