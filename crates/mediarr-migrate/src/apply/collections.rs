//! The collections Radarr monitors, whose films it adds by itself.
//!
//! A collection is monitored once in Mediarr, for the version films are usually added as, so
//! only the default install's are taken over; those of another install (`4K`) are reported.

use mediarr_core::Result;
use mediarr_movies::collections::{Collections, TakenOver};

use super::basics::{real, root_at, root_folders_here, tags_for};
use super::connect::availability;
use super::library::version_name;
use crate::ctx::{Ctx, Since};
use crate::print;
use crate::source::SourceData;
use crate::value as v;

const KIND: &str = "collection";

pub async fn collections(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list(KIND);
    ctx.tally.found(&src.key, KIND, records.iter().filter(|r| v::flag(r, "monitored")).count());
    if records.is_empty() {
        return Ok(());
    }
    let service = Collections::new(ctx.core.clone());
    let roots = root_folders_here(ctx).await?;
    let usual = ctx
        .core
        .library()
        .registry()
        .get("movie")
        .map(|d| d.default_version_name.clone())
        .unwrap_or_default();
    let version = version_name(src, &usual);
    let mut taken = Vec::new();
    for record in records {
        let Some(tmdb) = v::i(record, "tmdbId").filter(|id| *id > 0) else { continue };
        let id = tmdb.to_string();
        let name = v::name_of(record);
        let here = service.by_tmdb(tmdb).await?;
        let before = here.as_ref().filter(|here| ctx.mapped(src, KIND, &id) == Some(here.id));
        if !v::flag(record, "monitored") {
            if before.is_some_and(|here| here.monitored) {
                ctx.tally.unmapped(
                    &src.key,
                    format!("collection: {name}"),
                    "monitored",
                    Some("false".into()),
                    "it is no longer monitored there, and still is here; switch it off on its page if its films \
                     are not to be added any more",
                );
            }
            continue;
        }
        if version != usual {
            ctx.tally.skipped(
                &src.key,
                KIND,
                &name,
                format!(
                    "the films of {} are the version {version}, and Mediarr adds those of a collection as \
                     {usual}, so it was not monitored; do that on its page if they are to be added so",
                    src.key
                ),
            );
            continue;
        }
        // Only whether it is monitored is taken over of one that is here already.
        let print = print::of(&print::picked(record, &["monitored"]));
        if ctx.since(src, KIND, &id, &name, &print, |_| here.is_some()) != Since::Take {
            continue;
        }
        if before.is_some() || here.as_ref().is_some_and(|here| here.monitored) {
            ctx.tally.merged(&src.key, KIND);
            if let Some(here) = here {
                ctx.remember_as(src, KIND, &id, here.id, &name, &print).await?;
            }
            continue;
        }
        let path = v::text(record, "rootFolderPath");
        let Some(root) = root_at(ctx, &roots, "movie", &path).await.filter(|r| r.media_type == "movie")
        else {
            ctx.tally.skipped(
                &src.key,
                KIND,
                &name,
                format!(
                    "its films are added to {path}, which is no root folder of Mediarr; choose one on its page \
                     and monitor it there"
                ),
            );
            continue;
        };
        let profile =
            v::i(record, "qualityProfileId").and_then(|p| ctx.mapped(src, "qualityProfile", &p.to_string()));
        let mark = ctx.tally.mark();
        if profile.is_none() {
            ctx.tally.unmapped(
                &src.key,
                format!("collection: {name}"),
                "qualityProfileId",
                None,
                "its quality profile is not in Mediarr, so its films get the default one",
            );
        }
        if ctx.dry_run {
            ctx.tally.imported(&src.key, KIND);
            continue;
        }
        let tags = tags_for(ctx, src, record).await?;
        let new = TakenOver {
            tmdb_id: tmdb,
            title: name.clone(),
            root_folder_id: root.id,
            profile_id: profile,
            minimum_availability: v::get(record, "minimumAvailability")
                .and_then(availability)
                .unwrap_or("released")
                .to_string(),
            search_on_add: v::flag(record, "searchOnAdd"),
            tags: real(tags),
        };
        match service.take_over(new).await {
            Ok(target) => {
                ctx.tally.imported(&src.key, KIND);
                ctx.remember_as(src, KIND, &id, target, &name, &print).await?;
                taken.push(target);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, KIND, &name, e.to_string());
            }
        }
    }
    if !taken.is_empty() {
        service.refresh_soon(&taken).await?;
    }
    Ok(())
}
