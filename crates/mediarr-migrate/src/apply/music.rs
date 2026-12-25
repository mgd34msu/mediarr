//! Lidarr's metadata profiles.

use std::collections::{BTreeSet, HashSet};

use mediarr_core::Result;
use mediarr_music::profiles::{
    MetadataProfile, MetadataProfileInput, MetadataProfiles, PRIMARY_TYPES, ProfileEntry, RELEASE_STATUSES,
    SECONDARY_TYPES,
};
use serde_json::{Value, json};

use super::{counterpart, name_for};
use crate::ctx::{Ctx, Since};
use crate::print;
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

fn primary_types(record: &Value) -> Vec<ProfileEntry> {
    entries(record, "primaryAlbumTypes", &["albumType", "primaryAlbumType"], &PRIMARY_TYPES)
}

fn secondary_types(record: &Value) -> Vec<ProfileEntry> {
    entries(record, "secondaryAlbumTypes", &["albumType", "secondaryAlbumType"], &SECONDARY_TYPES)
}

fn statuses(record: &Value) -> Vec<ProfileEntry> {
    entries(record, "releaseStatuses", &["releaseStatus"], &RELEASE_STATUSES)
}

/// The fingerprint of a metadata profile.
fn print_of(record: &Value) -> String {
    print::of(&json!([v::name_of(record), primary_types(record), secondary_types(record), statuses(record)]))
}

pub async fn metadata_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("metadataProfile");
    ctx.tally.found(&src.key, "metadataProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let profiles = MetadataProfiles::new(ctx.core.clone());
    let mut existing: Vec<MetadataProfile> = match ctx.planned("metadataProfile") {
        Some(here) => here,
        None => profiles.list().await?,
    };
    // The profiles that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| ctx.same(src, "metadataProfile", &v::source_id(r)?, &print_of(r)))
        .collect();
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let print = print_of(record);
        let here: Vec<(i64, &str)> = existing.iter().map(|p| (p.id, p.name.as_str())).collect();
        if ctx.since_named(src, "metadataProfile", &id, &name, &print, &here) != Since::Take {
            continue;
        }
        let mut input = MetadataProfileInput {
            name: name.clone(),
            primary_album_types: primary_types(record),
            secondary_album_types: secondary_types(record),
            release_statuses: statuses(record),
        };
        // Lidarr's None profile is Mediarr's: both are fixed, and the same.
        let none = name.eq_ignore_ascii_case("None");
        let current = counterpart(
            ctx,
            src,
            ("metadataProfile", &id),
            &name,
            &existing,
            |p| (p.id, p.name.as_str()),
            |p| none || says_the_same(p, &input),
        )
        .filter(|p| !given.contains(&p.id));
        let target = current.map(|p| p.id);
        let parted = ctx
            .mapped(src, "metadataProfile", &id)
            .is_some_and(|b| Some(b) != target && existing.iter().any(|p| p.id == b));
        input.name = name_for(current.map(|p| p.name.as_str()), &name, &src.key, |wanted| {
            existing.iter().any(|p| p.name.eq_ignore_ascii_case(wanted))
        });
        let mark = ctx.tally.mark();
        if current.is_none() && input.name != name {
            let why = if parted {
                "it was shared with another install, and this import shows no such change there, so this one \
                 was added under this name; the artists that are here keep the one they have, so choose it for \
                 those it is for"
            } else {
                "there is another metadata profile of that name, so this one was added under this name"
            };
            ctx.tally.unmapped(
                &src.key,
                format!("metadata profile: {name}"),
                "name",
                Some(input.name.clone()),
                why,
            );
        }
        // The fixed profile, and one another install set up the same way, are left as they are.
        if let Some(kept) =
            target.filter(|t| none || !ctx.other_owners(src, "metadataProfile", *t).is_empty())
        {
            ctx.tally.merged(&src.key, "metadataProfile");
            given.insert(kept);
            ctx.remember_as(src, "metadataProfile", &id, kept, &name, &print).await?;
            continue;
        }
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
            given.insert(stand_in);
            ctx.remember_as(src, "metadataProfile", &id, stand_in, &name, &print).await?;
            existing.retain(|p| p.id != stand_in);
            existing.push(MetadataProfile {
                id: stand_in,
                name: input.name,
                primary_album_types: input.primary_album_types,
                secondary_album_types: input.secondary_album_types,
                release_statuses: input.release_statuses,
            });
            continue;
        }
        let outcome = match target {
            Some(t) => profiles.update(t, input).await.map(|p| (p, false)),
            None => profiles.create(input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "metadataProfile");
                } else {
                    ctx.tally.merged(&src.key, "metadataProfile");
                }
                given.insert(profile.id);
                ctx.remember_as(src, "metadataProfile", &id, profile.id, &name, &print).await?;
                existing.retain(|p| p.id != profile.id);
                existing.push(profile);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "metadataProfile", &name, e.to_string());
            }
        }
    }
    ctx.plan("metadataProfile", existing);
    Ok(())
}

/// Whether a metadata profile here and one to be written keep the same albums.
fn says_the_same(here: &MetadataProfile, input: &MetadataProfileInput) -> bool {
    let kept = |list: &[ProfileEntry]| -> BTreeSet<String> {
        list.iter().filter(|e| e.allowed).map(|e| e.name.to_lowercase()).collect()
    };
    kept(&here.primary_album_types) == kept(&input.primary_album_types)
        && kept(&here.secondary_album_types) == kept(&input.secondary_album_types)
        && kept(&here.release_statuses) == kept(&input.release_statuses)
}
