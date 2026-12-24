//! Tags and root folders.

use std::path::Path;

use mediarr_core::Result;
use mediarr_core::root_folders::{NewRootFolder, RootFolder};
use serde_json::Value;

use crate::ctx::Ctx;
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
        let target = match (existing, ctx.dry_run) {
            (Some(found), _) => {
                ctx.tally.merged(&src.key, "tag");
                found.id
            }
            (None, true) => match ctx.mapped(src, "tag", &id) {
                Some(stand_in) => {
                    ctx.tally.merged(&src.key, "tag");
                    stand_in
                }
                None => {
                    ctx.tally.imported(&src.key, "tag");
                    ctx.placeholder()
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
        ctx.remember(src, "tag", &id, target).await?;
    }
    Ok(())
}

/// The Mediarr tags of a record's source tags; those not imported are left out.
pub fn tags_of(ctx: &Ctx, src: &SourceData, record: &Value) -> Vec<i64> {
    let mut out: Vec<i64> =
        v::ids(record, "tags").into_iter().filter_map(|id| ctx.mapped(src, "tag", &id.to_string())).collect();
    out.sort_unstable();
    out.dedup();
    out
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
    let mut existing = ctx.core.root_folders().list(None).await?;
    for folder in records {
        let Some(id) = v::source_id(folder) else { continue };
        let Some(path) = v::s(folder, "path") else {
            ctx.tally.skipped(&src.key, "rootFolder", format!("#{id}"), "it has no path");
            continue;
        };
        match root_at(ctx, &existing, media_type, &path).await {
            Some(found) if found.media_type == media_type => {
                ctx.tally.merged(&src.key, "rootFolder");
                ctx.remember(src, "rootFolder", &id, found.id).await?;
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
        if ctx.dry_run {
            match ctx.core.fs().metadata(Path::new(&path)).await {
                Ok(meta) if meta.is_dir() => {
                    let stand_in = ctx.mapped(src, "rootFolder", &id).unwrap_or_else(|| ctx.placeholder());
                    ctx.tally.imported(&src.key, "rootFolder");
                    ctx.remember(src, "rootFolder", &id, stand_in).await?;
                }
                Ok(_) => {
                    ctx.tally.skipped(&src.key, "rootFolder", &path, "it is not a directory on this machine")
                }
                Err(e) => ctx.tally.skipped(
                    &src.key,
                    "rootFolder",
                    &path,
                    format!(
                        "it cannot be reached from this machine ({e}); its titles come over without a root folder \
                         and are attached when it is added, or map it to a folder of this machine"
                    ),
                ),
            }
            continue;
        }
        let added = ctx
            .core
            .root_folders()
            .add(NewRootFolder { media_type: media_type.to_string(), path: path.clone(), name: None })
            .await;
        match added {
            Ok(folder) => {
                ctx.tally.imported(&src.key, "rootFolder");
                ctx.remember(src, "rootFolder", &id, folder.id).await?;
                existing.push(folder);
            }
            Err(e) => ctx.tally.skipped(
                &src.key,
                "rootFolder",
                &path,
                format!("{e}; its titles come over without a root folder and are attached when it is added"),
            ),
        }
    }
    Ok(())
}
