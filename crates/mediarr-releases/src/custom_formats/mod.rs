//! Custom formats: their model, matching and scoring, and their import and export.

pub mod file;
pub mod import;
pub mod matching;
pub mod model;
pub mod schema;

pub use file::{FileFormats, KnownFile, flag_bits_by_name, original_language_of};
pub use import::{CustomFormatDraft, export_json, export_json_for, import_json, import_json_for};
pub use matching::{
    FormatInput, indexer_flag_bits, matches, matching, satisfied, validate, validate_specifications,
};
pub use model::*;
pub use schema::{
    ConditionFieldSchema, ConditionFieldType, ConditionOption, ConditionSchema, condition_schema,
};
