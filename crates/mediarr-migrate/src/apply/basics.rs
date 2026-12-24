//! Tags and root folders.

use std::path::Path;

use mediarr_core::root_folders::{NewRootFolder, RootFolder};
use mediarr_core::{Error, Result};
use serde_json::{Value, json};

use crate::ctx::{Ctx, Since};
use crate::print;
use crate::source::SourceData;
use crate::value as v;

/// A label as Mediarr writes tags: lower case, letters, digits and dashes.
fn label_of(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

pub async fn tags(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("tag");
    ctx.tally.found(&src.key, "tag", records.len());
    for tag in records {
        let Some(id) = v::source_id(tag) else { continue };
        let raw = v::text(tag, "label");
        let label = label_of(&raw);
        if mediarr_core::tags::normalize_label(&label).is_err() {
            ctx.tally.skipped(&src.key, "tag", &raw, "the label has no letters or digits");
            continue;
        }
        let existing = ctx.core.tags().find_by_label(&label).await?;
        let print = print::of(&json!(label));
        // One that was removed and made again under its name is here.
        match ctx.since(src, "tag", &id, &label, &print, |_| existing.is_some()) {
            Since::Take => {}
            Since::Same(_) => {
                if let Some(found) = existing {
                    ctx.remember(src, "tag", &id, found.id).await?;
                }
                continue;
            }
            Since::Removed => {
                ctx.removed_tags.insert(Ctx::key(src, "tag", &id), label);
                continue;
            }
        }
        let target = match (existing, ctx.dry_run) {
            (Some(found), _) => {
                ctx.tally.merged(&src.key, "tag");
                found.id
            }
            (None, true) => match ctx.mapped(src, "tag", &id).or_else(|| ctx.planned_named("tag", &label)) {
                Some(stand_in) => {
                    ctx.tally.merged(&src.key, "tag");
                    stand_in
                }
                None => {
                    ctx.tally.imported(&src.key, "tag");
                    let stand_in = ctx.placeholder();
                    ctx.plan_name("tag", &label, stand_in);
                    stand_in
                }
            },
            (None, false) => match ctx.core.tags().ensure(&label).await {
                Ok(created) => {
                    ctx.tally.imported(&src.key, "tag");
                    created.id
                }
                Err(e) => {
                    ctx.tally.failed(&src.key, "tag", &raw, e.to_string());
                    continue;
                }
            },
        };
        ctx.remember_as(src, "tag", &id, target, &label, &print).await?;
    }
    Ok(())
}

/// The Mediarr tags of a record that is taken in. A tag that was removed here is made again for
/// it: Mediarr clears away tags nothing uses any more, and this record uses it.
pub async fn tags_for(ctx: &mut Ctx, src: &SourceData, record: &Value) -> Result<Vec<i64>> {
    for id in v::ids(record, "tags") {
        let id = id.to_string();
        let key = Ctx::key(src, "tag", &id);
        let Some(label) = ctx.removed_tags.remove(&key) else { continue };
        let target = match (ctx.core.tags().find_by_label(&label).await?, ctx.dry_run) {
            (Some(found), _) => found.id,
            (None, false) => ctx.core.tags().ensure(&label).await?.id,
            (None, true) => match ctx.planned_named("tag", &label) {
                Some(stand_in) => stand_in,
                None => {
                    let stand_in = ctx.placeholder();
                    ctx.plan_name("tag", &label, stand_in);
                    stand_in
                }
            },
        };
        ctx.tally.back_again(&src.key, "tag", &label);
        ctx.remember_as(src, "tag", &id, target, &label, &print::of(&json!(label))).await?;
    }
    Ok(tags_of(ctx, src, record))
}

/// The Mediarr tags of a record's source tags; those that are not here are left out.
pub fn tags_of(ctx: &Ctx, src: &SourceData, record: &Value) -> Vec<i64> {
    let mut out: Vec<i64> =
        v::ids(record, "tags").into_iter().filter_map(|id| ctx.mapped(src, "tag", &id.to_string())).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The root folders there are, and in a dry run those it would have added.
pub async fn root_folders_here(ctx: &Ctx) -> Result<Vec<RootFolder>> {
    Ok(match ctx.planned("rootFolder") {
        Some(roots) => roots,
        None => ctx.core.root_folders().list(None).await?,
    })
}

/// Real tags only: what may be written to the database.
pub fn real(ids: Vec<i64>) -> Vec<i64> {
    ids.into_iter().filter(|id| *id > 0).collect()
}

/// The root folder an install means by `path`: the one of that name, else the one that leads
/// to the same folder, as a root folder is kept at the place a link leads to. Of several, one
/// of the media type asked for.
pub async fn root_at<'a>(
    ctx: &Ctx,
    roots: &'a [RootFolder],
    media_type: &str,
    path: &str,
) -> Option<&'a RootFolder> {
    let trimmed = |p: &str| p.trim_end_matches(['/', '\\']).to_string();
    let wanted = trimmed(path);
    let mut found: Vec<&RootFolder> = roots.iter().filter(|f| trimmed(&f.path) == wanted).collect();
    if found.is_empty() && Path::new(path).is_absolute() {
        for root in roots {
            if ctx.core.fs().is_one_place(Path::new(&root.path), Path::new(path)).await {
                found.push(root);
            }
        }
    }
    found.iter().find(|f| f.media_type == media_type).or_else(|| found.first()).copied()
}

pub async fn root_folders(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = src.app.and_then(|a| a.media_type()) else { return Ok(()) };
    let records = src.list("rootFolder");
    ctx.tally.found(&src.key, "rootFolder", records.len());
    let mut existing = root_folders_here(ctx).await?;
    for folder in records {
        let Some(id) = v::source_id(folder) else { continue };
        let Some(path) = v::s(folder, "path") else {
            ctx.tally.skipped(&src.key, "rootFolder", format!("#{id}"), "it has no path");
            continue;
        };
        let print = print::of(&json!(path));
        let found = root_at(ctx, &existing, media_type, &path).await.map(|f| f.id);
        let here = |id| found.is_some() || existing.iter().any(|f| f.id == id);
        match ctx.since(src, "rootFolder", &id, &path, &print, here) {
            Since::Take => {}
            // One that was removed and added again is here under another id.
            Since::Same(before) => {
                let target = found.unwrap_or(before);
                ctx.remember(src, "rootFolder", &id, target).await?;
                continue;
            }
            Since::Removed => continue,
        }
        match root_at(ctx, &existing, media_type, &path).await {
            Some(found) if found.media_type == media_type => {
                ctx.tally.merged(&src.key, "rootFolder");
                ctx.remember_as(src, "rootFolder", &id, found.id, &path, &print).await?;
                continue;
            }
            Some(found) => {
                ctx.tally.skipped(
                    &src.key,
                    "rootFolder",
                    &path,
                    format!("it is already a root folder of another media type ({})", found.media_type),
                );
                continue;
            }
            None => {}
        }
        // Looked at before anything is stored, so that a dry run says the same as the import.
        match ctx.core.fs().metadata(Path::new(&path)).await {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                ctx.tally.skipped(&src.key, "rootFolder", &path, "it is not a directory on this machine");
                continue;
            }
            Err(e) => {
                ctx.tally.skipped(
                    &src.key,
                    "rootFolder",
                    &path,
                    format!(
                        "it cannot be reached from this machine ({e}); its titles come over without a root \
                         folder and are attached when it is added, or map it to a folder of this machine"
                    ),
                );
                continue;
            }
        }
        let new = NewRootFolder { media_type: media_type.to_string(), path: path.clone(), name: None };
        let refused = |e: Error| {
            format!("{e}; its titles come over without a root folder and are attached when it is added")
        };
        if ctx.dry_run {
            let there: Vec<String> = existing.iter().map(|r| r.path.clone()).collect();
            if let Err(e) = ctx.core.root_folders().check_new(&new, &there).await {
                ctx.tally.skipped(&src.key, "rootFolder", &path, refused(e));
                continue;
            }
            let stand_in = ctx.mapped(src, "rootFolder", &id).unwrap_or_else(|| ctx.placeholder());
            ctx.tally.imported(&src.key, "rootFolder");
            ctx.remember_as(src, "rootFolder", &id, stand_in, &path, &print).await?;
            let real = ctx.core.fs().real_path(Path::new(&path)).await.to_string_lossy().into_owned();
            existing.push(RootFolder {
                id: stand_in,
                media_type: media_type.to_string(),
                name: real.clone(),
                path: real,
                created_at: mediarr_db::now(),
                accessible: true,
                free_space: None,
                total_space: None,
                unmapped_folders: Vec::new(),
            });
            continue;
        }
        match ctx.core.root_folders().add(new).await {
            Ok(folder) => {
                ctx.tally.imported(&src.key, "rootFolder");
                ctx.remember_as(src, "rootFolder", &id, folder.id, &path, &print).await?;
                existing.push(folder);
            }
            Err(e) => ctx.tally.skipped(&src.key, "rootFolder", &path, refused(e)),
        }
    }
    ctx.plan("rootFolder", existing);
    Ok(())
}
