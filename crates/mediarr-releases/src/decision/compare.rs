//! The order of releases: best first (upstream's `DownloadDecisionComparer` of each kind).

use std::cmp::Ordering;

use mediarr_indexers::model::Protocol;

use super::specs::year_score;
use super::{Candidate, Decision, DecisionContext, SeriesType};
use crate::custom_formats::indexer_flag_bits;
use crate::kind::ReleaseKind;
use crate::quality::ProperDownloadType;

const MEGABYTE: i64 = 1024 * 1024;

fn cmp_f64(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// Upstream's `Round(level)` of a size: toward zero, to a multiple of the level.
fn round_to(value: i64, level: i64) -> i64 {
    (value / level) * level
}

fn quality(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    let (a, b) = (&x.candidate.parsed.quality, &y.candidate.parsed.quality);
    let by_index =
        ctx.profile.index_of(a.quality.id, false).compare(&ctx.profile.index_of(b.quality.id, false), true);
    if ctx.settings.download_propers_and_repacks == ProperDownloadType::DoNotPrefer {
        return by_index;
    }
    by_index.then_with(|| a.revision.compare(&b.revision))
}

fn format_score(x: &Decision, y: &Decision) -> Ordering {
    x.candidate.format_score.cmp(&y.candidate.format_score)
}

fn preferred_terms(x: &Decision, y: &Decision) -> Ordering {
    x.candidate.preferred_score.cmp(&y.candidate.preferred_score)
}

fn protocol(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    let preferred = ctx.delay_profile().preferred_protocol;
    (x.candidate.protocol == preferred).cmp(&(y.candidate.protocol == preferred))
}

fn indexer_priority(x: &Decision, y: &Decision) -> Ordering {
    y.candidate.indexer.priority.cmp(&x.candidate.indexer.priority)
}

/// Radarr's `ScoreFlags`: double upload, freeleech, approved, golden and internal count 2,
/// halfleech 1.
fn flag_score(ctx: &DecisionContext, d: &Decision) -> i32 {
    let release = &d.candidate.release;
    let bits = indexer_flag_bits(
        ctx.kind,
        &release.indexer_flags,
        release.download_volume_factor,
        release.upload_volume_factor,
    );
    crate::custom_formats::indexer_flags(ctx.kind)
        .into_iter()
        .filter(|(bit, _)| bits & bit == *bit)
        .map(|(_, name)| match name {
            "G_DoubleUpload" | "G_Freeleech" | "PTP_Approved" | "PTP_Golden" | "G_Internal"
            | "DoubleUpload" | "Freeleech" | "Internal" => 2,
            "G_Halfleech" | "Halfleech" => 1,
            _ => 0,
        })
        .sum()
}

fn indexer_flags(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    if !ctx.settings.prefer_indexer_flags {
        return Ordering::Equal;
    }
    flag_score(ctx, x).cmp(&flag_score(ctx, y))
}

fn log_rounded(value: Option<i32>) -> f64 {
    match value {
        Some(v) if v > 0 => f64::from(v).log10().round(),
        _ => 0.0,
    }
}

fn peers_if_torrent(x: &Decision, y: &Decision) -> Ordering {
    if x.candidate.protocol != Protocol::Torrent || y.candidate.protocol != Protocol::Torrent {
        return Ordering::Equal;
    }
    cmp_f64(log_rounded(x.candidate.release.seeders), log_rounded(y.candidate.release.seeders))
        .then_with(|| cmp_f64(log_rounded(x.candidate.release.peers), log_rounded(y.candidate.release.peers)))
}

fn age_score(ctx: &DecisionContext, d: &Decision) -> f64 {
    let age = d.candidate.age(ctx.now);
    let hours = age.num_milliseconds() as f64 / 3_600_000.0;
    let days = age.num_days();
    if hours < 1.0 {
        1000.0
    } else if hours <= 24.0 {
        100.0
    } else if days <= 7 {
        10.0
    } else {
        -(days as f64).log10().round()
    }
}

fn age_if_usenet(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    if x.candidate.protocol != Protocol::Usenet || y.candidate.protocol != Protocol::Usenet {
        return Ordering::Equal;
    }
    cmp_f64(age_score(ctx, x), age_score(ctx, y))
}

/// The minutes a film's or a series' release holds, which the preferred size is per: those of
/// all its episodes together, so that a season pack is not measured against one of them.
fn minutes(ctx: &DecisionContext, c: &Candidate) -> i64 {
    let usual = ctx.target.runtime;
    if c.item_ids.is_empty() {
        return i64::from(usual);
    }
    ctx.target
        .items
        .iter()
        .filter(|i| c.item_ids.contains(&i.id))
        .map(|i| i64::from(if i.runtime > 0 { i.runtime } else { usual }))
        .sum()
}

/// The size's closeness to the preferred size (negative distance), else the size itself.
fn size_score(ctx: &DecisionContext, d: &Decision) -> i64 {
    let c = &d.candidate;
    let (_, _, preferred) = ctx.size_limits(c.parsed.quality.quality.id);
    let size = c.size();
    match ctx.kind {
        ReleaseKind::Music => {
            let duration: i64 =
                ctx.target.items.iter().filter(|i| c.item_ids.contains(&i.id)).map(|i| i.max_duration).sum();
            match preferred {
                Some(p) if duration > 0 => {
                    let wanted = duration.saturating_mul((p * 128.0) as i64);
                    -round_to(size - wanted, 100 * MEGABYTE).abs()
                }
                _ => round_to(size, 100 * MEGABYTE),
            }
        }
        _ => {
            let runtime = minutes(ctx, c);
            match preferred {
                Some(p) if runtime > 0 => {
                    let wanted = runtime.saturating_mul((p * MEGABYTE as f64) as i64);
                    -round_to(size - wanted, 200 * MEGABYTE).abs()
                }
                _ => round_to(size, 200 * MEGABYTE),
            }
        }
    }
}

fn size(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    size_score(ctx, x).cmp(&size_score(ctx, y))
}

fn episode_count(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    let full = |d: &Decision| d.candidate.parsed.episode.as_ref().is_some_and(|e| e.full_season);
    let by_pack = full(x).cmp(&full(y));
    if by_pack != Ordering::Equal {
        return by_pack;
    }
    let (a, b) = (x.candidate.item_ids.len(), y.candidate.item_ids.len());
    if ctx.target.series_type == SeriesType::Anime { a.cmp(&b) } else { b.cmp(&a) }
}

fn episode_number(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    let first = |d: &Decision| {
        ctx.target
            .items
            .iter()
            .filter(|i| d.candidate.item_ids.contains(&i.id))
            .map(|i| i.number)
            .min()
            .unwrap_or(0)
    };
    first(y).cmp(&first(x))
}

fn album_count(x: &Decision, y: &Decision) -> Ordering {
    let disco = |d: &Decision| d.candidate.parsed.album.as_ref().is_some_and(|a| a.discography);
    disco(x).cmp(&disco(y)).then_with(|| y.candidate.item_ids.len().cmp(&x.candidate.item_ids.len()))
}

fn year_match(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    cmp_f64(year_score(ctx, &x.candidate), year_score(ctx, &y.candidate))
}

/// Compares two decisions: `Greater` when `x` is the better release.
pub fn compare(ctx: &DecisionContext, x: &Decision, y: &Decision) -> Ordering {
    match ctx.kind {
        ReleaseKind::Movie => quality(ctx, x, y)
            .then_with(|| format_score(x, y))
            .then_with(|| preferred_terms(x, y))
            .then_with(|| protocol(ctx, x, y))
            .then_with(|| indexer_priority(x, y))
            .then_with(|| indexer_flags(ctx, x, y))
            .then_with(|| peers_if_torrent(x, y))
            .then_with(|| age_if_usenet(ctx, x, y))
            .then_with(|| size(ctx, x, y)),
        ReleaseKind::Episode => quality(ctx, x, y)
            .then_with(|| format_score(x, y))
            .then_with(|| preferred_terms(x, y))
            .then_with(|| protocol(ctx, x, y))
            .then_with(|| episode_count(ctx, x, y))
            .then_with(|| episode_number(ctx, x, y))
            .then_with(|| indexer_priority(x, y))
            .then_with(|| peers_if_torrent(x, y))
            .then_with(|| age_if_usenet(ctx, x, y))
            .then_with(|| size(ctx, x, y)),
        ReleaseKind::Music => quality(ctx, x, y)
            .then_with(|| format_score(x, y))
            .then_with(|| preferred_terms(x, y))
            .then_with(|| year_match(ctx, x, y))
            .then_with(|| protocol(ctx, x, y))
            .then_with(|| indexer_priority(x, y))
            .then_with(|| peers_if_torrent(x, y))
            .then_with(|| album_count(x, y))
            .then_with(|| age_if_usenet(ctx, x, y))
            .then_with(|| size(ctx, x, y)),
    }
}

/// The decisions, best first.
pub fn prioritize(mut decisions: Vec<Decision>, ctx: &DecisionContext) -> Vec<Decision> {
    decisions.sort_by(|x, y| compare(ctx, y, x));
    decisions
}
