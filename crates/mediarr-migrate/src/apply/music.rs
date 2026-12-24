//! Lidarr's metadata profiles.

use mediarr_core::Result;
use mediarr_music::profiles::{
    MetadataProfileInput, MetadataProfiles, PRIMARY_TYPES, ProfileEntry, RELEASE_STATUSES, SECONDARY_TYPES,
};
use serde_json::Value;

use crate::ctx::Ctx;
use crate::source::SourceData;
use crate::value as v;

/// The entries of one list of a profile. The API names each type in an object under
/// `inner`; the database gives its number, which is its place in Lidarr's list (the order
/// Mediarr lists them in).
fn entries(record: &Value, key: &str, inner: &[&str], all: &[&str]) -> Vec<ProfileEntry> {
    v::arr(record, key)
        .iter()
        .filter_map(|entry| {
            let named = inner.iter().find_map(|k| v::get(entry, k))?;
            let name = match named {
                Value::Object(_) => v::s(named, "name")?,
                Value::String(s) => s.clone(),
                other => all.get(usize::try_from(v::as_i64(other)?).ok()?)?.to_string(),
            };
            let name = all.iter().find(|n| {
                n.eq_ignore_ascii_case(&name)
                    || n.replace('-', "").eq_ignore_ascii_case(&name.replace(['-', ' '], ""))
            })?;
            Some(ProfileEntry { name: (*name).to_string(), allowed: v::flag(entry, "allowed") })
        })
        .collect()
}

pub async fn metadata_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("metadataProfile");
    ctx.tally.found(&src.key, "metadataProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let profiles = MetadataProfiles::new(ctx.core.clone());
    let mut existing = profiles.list().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let input = MetadataProfileInput {
            name: name.clone(),
            primary_album_types: entries(
                record,
                "primaryAlbumTypes",
                &["albumType", "primaryAlbumType"],
                &PRIMARY_TYPES,
            ),
            secondary_album_types: entries(
                record,
                "secondaryAlbumTypes",
                &["albumType", "secondaryAlbumType"],
                &SECONDARY_TYPES,
            ),
            release_statuses: entries(record, "releaseStatuses", &["releaseStatus"], &RELEASE_STATUSES),
        };
        let target = ctx
            .mapped(src, "metadataProfile", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| existing.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id))
            .or_else(|| ctx.planned_named("metadataProfile", &name));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "metadataProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "metadataProfile");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "metadataProfile", &id, stand_in).await?;
            ctx.plan_name("metadataProfile", &name, stand_in);
            continue;
        }
        let outcome = match target {
            // Lidarr's None profile is Mediarr's: both are fixed, and the same.
            Some(t) if existing.iter().any(|p| p.id == t && p.name.eq_ignore_ascii_case("None")) => {
                profiles.get(t).await.map(|p| (p, false))
            }
            Some(t) => profiles.update(t, input).await.map(|p| (p, false)),
            None => profiles.create(input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "metadataProfile");
                    existing.push(profile.clone());
                } else {
                    ctx.tally.merged(&src.key, "metadataProfile");
                }
                ctx.remember(src, "metadataProfile", &id, profile.id).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "metadataProfile", &name, e.to_string()),
        }
    }
    Ok(())
}
