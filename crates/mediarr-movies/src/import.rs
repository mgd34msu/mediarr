//! The movie's part of the import pipeline: a movie is one file, named from the movie.

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Core;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_core::media_settings::{FileDate, MediaManagementSettings};
use mediarr_import::MediaImport;
use mediarr_releases::ReleaseKind;
use mediarr_releases::naming::{NamingFile, NamingSubject, NamingTitle};
use mediarr_releases::parser::clean_title_for;
use mediarr_releases::parser::model::ParsedRelease;
use serde_json::Value;

use crate::data;

#[derive(Debug, Clone)]
pub struct MovieImport {
    core: Core,
}

impl MovieImport {
    pub fn new(core: Core) -> Self {
        Self { core }
    }
}

fn date(data: &Value, key: &str) -> Option<DateTime<Utc>> {
    let raw = data.get(key)?.as_str()?;
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

impl MediaImport for MovieImport {
    fn kind(&self) -> ReleaseKind {
        ReleaseKind::Movie
    }

    fn script_prefix(&self) -> &'static str {
        "Radarr"
    }

    /// Upstream's `ParsingService.GetMovie`: by the TMDB or IMDb id the name carries, else by
    /// its title (or any other name of the movie) and year.
    fn find_title(&self, titles: &[Title], parsed: &ParsedRelease) -> Option<i64> {
        let movie = parsed.movie.as_ref()?;
        if let Some(tmdb) = movie.tmdb_id.filter(|t| *t > 0) {
            let value = tmdb.to_string();
            if let Some(found) = titles.iter().find(|t| t.links.get("tmdb") == Some(&value)) {
                return Some(found.id);
            }
        }
        if let Some(imdb) = movie.imdb_id.as_deref().filter(|i| !i.is_empty())
            && let Some(found) =
                titles.iter().find(|t| t.links.get("imdb").is_some_and(|v| v.eq_ignore_ascii_case(imdb)))
        {
            return Some(found.id);
        }
        for name in &movie.titles {
            let clean = clean_title_for(ReleaseKind::Movie, name);
            if clean.is_empty() {
                continue;
            }
            let fitting: Vec<&Title> = titles
                .iter()
                .filter(|t| data::names_of(t).iter().any(|n| clean_title_for(ReleaseKind::Movie, n) == clean))
                .filter(|t| match (movie.year, t.year) {
                    (Some(y), Some(ty)) if y > 0 => (y - ty).abs() <= 1,
                    _ => true,
                })
                .collect();
            match fitting.as_slice() {
                [one] => return Some(one.id),
                [] => continue,
                many => {
                    // More than one remake: the exact year decides.
                    if let Some(exact) = many.iter().find(|t| movie.year.is_some() && t.year == movie.year) {
                        return Some(exact.id);
                    }
                }
            }
        }
        None
    }

    fn items_of(
        &self,
        _detail: &TitleDetail,
        _local: &mediarr_import::local::LocalFile,
    ) -> Result<Vec<i64>, String> {
        Ok(Vec::new())
    }

    fn naming_title(&self, detail: &TitleDetail) -> NamingTitle {
        data::naming_title(&detail.title)
    }

    fn naming_subject(&self, detail: &TitleDetail, _items: &[i64], file: NamingFile) -> NamingSubject {
        NamingSubject { title: data::naming_title(&detail.title), file, ..Default::default() }
    }

    fn runtime(&self, detail: &TitleDetail, _items: &[i64]) -> Option<i64> {
        detail.title.data.get("runtime").and_then(Value::as_i64).filter(|r| *r > 0)
    }

    /// Upstream's `ChangeFileDate`: the day in cinemas, or that of the disc release and else
    /// the digital one, as the setting says.
    fn release_date(&self, detail: &TitleDetail, _items: &[i64]) -> Option<DateTime<Utc>> {
        let data = &detail.title.data;
        match self.core.settings().get::<MediaManagementSettings>().file_date {
            FileDate::LocalAirDate => date(data, "inCinemas"),
            _ => date(data, "physicalRelease").or_else(|| date(data, "digitalRelease")),
        }
    }
}
