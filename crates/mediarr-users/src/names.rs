//! The names and pictures of the titles of requests and issues that came from another program:
//! Jellyseerr and Overseerr hand out the number of a title alone.

use std::collections::BTreeMap;

use mediarr_core::events::Action;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ColumnTrait, Condition, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder};

use crate::entity::{issue, request};
use crate::error::{Error, Result};
use crate::media::Summary;
use crate::placement::Stop;
use crate::service::Users;

/// So many titles in a row that cannot be looked up end a run: TMDB is away, or has no key.
const GIVE_UP_AFTER: usize = 20;
/// At most this many titles are looked up in one run, which the availability of requests waits
/// for: reading a long series takes a while.
const TITLES_A_RUN: usize = 200;

/// What a title is called until its name is known.
pub fn by_number(tmdb: i64) -> String {
    format!("TMDB {tmdb}")
}

/// The titles looked up in one run, `None` for those that could not be.
#[derive(Default)]
struct Seen {
    titles: BTreeMap<(String, String), Option<Summary>>,
    failed_in_a_row: usize,
}

impl Users {
    /// Gives requests and issues without a name or a picture those of their title, and returns
    /// how many got something. What cannot be looked up now is tried again the next time, and so
    /// is what is left at a `stop`.
    pub async fn name_titles(&self, stop: Stop<'_>) -> Result<u64> {
        let mut seen = Seen::default();
        let mut named = 0;
        let bare =
            Condition::all().add(request::Column::Poster.is_null()).add(request::Column::Backdrop.is_null());
        let wanting = Condition::any().add(request::Column::Title.starts_with("TMDB ")).add(bare);
        let requests = request::Entity::find()
            .filter(request::Column::Source.eq("tmdb"))
            .filter(wanting)
            .order_by_desc(request::Column::CreatedAt)
            .all(self.conn())
            .await?;
        for row in requests {
            if stop() {
                return Ok(named);
            }
            let Some(found) = self.look_up(&mut seen, &row.media_type, &row.foreign_id).await else {
                continue;
            };
            let nameless = row.title == format!("TMDB {}", row.foreign_id);
            if !nameless && found.poster.is_none() && found.backdrop.is_none() {
                continue;
            }
            let (id, year) = (row.id, row.year);
            let mut row = row.into_active_model();
            if nameless {
                row.title = Set(found.title.chars().take(500).collect());
            }
            row.year = Set(year.or(found.year));
            row.poster = Set(found.poster.clone());
            row.backdrop = Set(found.backdrop.clone());
            // Minutes can go by between reading the rows and this one's turn: a request removed
            // meanwhile needs no name, and the others still do.
            let given = request::Entity::update_many()
                .set(row)
                .filter(request::Column::Id.eq(id))
                .exec(self.conn())
                .await?;
            if given.rows_affected == 0 {
                continue;
            }
            let view = match self.request_view(id).await {
                Ok(view) => view,
                Err(Error::NotFound(_)) => continue,
                Err(other) => return Err(other),
            };
            self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
            named += 1;
        }
        let wanting = Condition::any()
            .add(issue::Column::Title.starts_with("TMDB "))
            .add(issue::Column::Poster.is_null());
        let issues = issue::Entity::find()
            .filter(issue::Column::Source.eq("tmdb"))
            .filter(wanting)
            .order_by_desc(issue::Column::CreatedAt)
            .all(self.conn())
            .await?;
        for row in issues {
            if stop() {
                break;
            }
            let Some(found) = self.look_up(&mut seen, &row.media_type, &row.foreign_id).await else {
                continue;
            };
            let nameless = row.title == format!("TMDB {}", row.foreign_id);
            if !nameless && found.poster.is_none() {
                continue;
            }
            let id = row.id;
            let mut row = row.into_active_model();
            if nameless {
                row.title = Set(found.title.chars().take(500).collect());
            }
            row.poster = Set(found.poster.clone());
            // As above: nothing is left to do for an issue removed meanwhile.
            let given = issue::Entity::update_many()
                .set(row)
                .filter(issue::Column::Id.eq(id))
                .exec(self.conn())
                .await?;
            named += given.rows_affected;
        }
        Ok(named)
    }

    async fn look_up(&self, seen: &mut Seen, media_type: &str, id: &str) -> Option<Summary> {
        let key = (media_type.to_string(), id.to_string());
        if let Some(known) = seen.titles.get(&key) {
            return known.clone();
        }
        if seen.failed_in_a_row >= GIVE_UP_AFTER || seen.titles.len() >= TITLES_A_RUN {
            return None;
        }
        let found = match self.summary(media_type, "tmdb", id).await {
            Ok((summary, _)) => Some(summary),
            Err(error) => {
                tracing::debug!(media_type, id, %error, "the title of a request could not be looked up");
                None
            }
        };
        seen.failed_in_a_row = if found.is_some() { 0 } else { seen.failed_in_a_row + 1 };
        seen.titles.insert(key, found.clone());
        found
    }
}
