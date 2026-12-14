//! What the pipeline asks of a media type: which of its titles and items a file is of, and
//! what its files are named from. Everything else about files is the same for every media
//! type and lives in this crate.

use chrono::{DateTime, Utc};
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_releases::ReleaseKind;
use mediarr_releases::naming::{NamingFile, NamingSubject, NamingTitle};
use mediarr_releases::parser::model::ParsedRelease;

/// The part of importing that belongs to a media type.
pub trait MediaImport: Send + Sync + 'static {
    /// The kind of release the media type's files are named and parsed as.
    fn kind(&self) -> ReleaseKind;

    /// The start of the names of the environment variables scripts are given, such as
    /// `Radarr`, so scripts written for the application this replaces keep working.
    fn script_prefix(&self) -> &'static str;

    /// The title of `titles` a parsed file or folder name is of, if exactly one fits.
    fn find_title(&self, titles: &[Title], parsed: &ParsedRelease) -> Option<i64>;

    /// The items of the title a file holds; empty for a title that is a single file. `Err`
    /// says why the file is not of the title.
    fn items_of(&self, detail: &TitleDetail, parsed: &ParsedRelease) -> Result<Vec<i64>, String>;

    /// The title as names are built from it.
    fn naming_title(&self, detail: &TitleDetail) -> NamingTitle;

    /// Everything a file holding `items` is named from.
    fn naming_subject(&self, detail: &TitleDetail, items: &[i64], file: NamingFile) -> NamingSubject;

    /// Minutes the content of `items` runs, for telling samples apart.
    fn runtime(&self, detail: &TitleDetail, items: &[i64]) -> Option<i64>;

    /// When the content of `items` came out, for the file date setting.
    fn release_date(&self, detail: &TitleDetail, items: &[i64]) -> Option<DateTime<Utc>>;
}
