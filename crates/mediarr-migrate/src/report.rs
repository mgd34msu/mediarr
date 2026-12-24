//! The reconciliation report: counts per install and kind of record, the settings that found
//! no place, and the credentials the installs would not give out. Written as JSON and as
//! Markdown.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::model::{KindCount, MaskedCredential, Reason, Report, UnmappedSetting};

/// How many reasons of each list a count keeps; the count itself is always whole.
pub const REASONS_KEPT: usize = 200;

/// What each kind of record is called in the report.
pub fn label_of(kind: &str) -> &'static str {
    match kind {
        "connection" => "Connection",
        "tag" => "Tags",
        "rootFolder" => "Root folders",
        "qualityDefinition" => "Quality definitions",
        "customFormat" => "Custom formats",
        "qualityProfile" => "Quality profiles",
        "delayProfile" => "Delay profiles",
        "releaseProfile" => "Release profiles",
        "metadataProfile" => "Metadata profiles",
        "languageProfile" => "Language profiles",
        "appProfile" => "Indexer app profiles",
        "indexerProxy" => "Indexer proxies",
        "indexer" => "Indexers",
        "downloadClient" => "Download clients",
        "remotePathMapping" => "Remote path mappings",
        "naming" => "Naming",
        "mediaManagement" => "Media management",
        "notification" => "Notifications",
        "importList" => "Import lists",
        "importListExclusion" => "Import list exclusions",
        "mediaServer" => "Media servers",
        "title" => "Titles",
        "collection" => "Monitored collections",
        "version" => "Versions",
        "item" => "Items",
        "mediaFile" => "Media files",
        "history" => "History",
        "blocklist" => "Blocklist",
        "subtitleSettings" => "Subtitle settings",
        "subtitleProfile" => "Subtitle language profiles",
        "subtitleProvider" => "Subtitle providers",
        "subtitleTitle" => "Subtitle profiles of titles",
        "subtitleHistory" => "Subtitle history",
        "requestSettings" => "Request settings",
        "seerrAgent" => "Notifications of requests",
        "user" => "Users",
        "request" => "Requests",
        "issue" => "Issues",
        "issueComment" => "Issue comments",
        _ => "Other",
    }
}

/// The report as it is built during a run.
#[derive(Debug, Default)]
pub struct Tally {
    counts: Vec<KindCount>,
    index: HashMap<(String, String), usize>,
    unmapped: Vec<UnmappedSetting>,
    masked: Vec<MaskedCredential>,
}

impl Tally {
    fn entry(&mut self, source: &str, kind: &str) -> &mut KindCount {
        let key = (source.to_string(), kind.to_string());
        let at = match self.index.get(&key) {
            Some(at) => *at,
            None => {
                self.counts.push(KindCount {
                    source: source.to_string(),
                    kind: kind.to_string(),
                    label: label_of(kind).to_string(),
                    found: 0,
                    imported: 0,
                    merged: 0,
                    skipped: 0,
                    failed: 0,
                    unchanged: 0,
                    left_removed: 0,
                    updated: 0,
                    updated_items: Vec::new(),
                    left_removed_items: Vec::new(),
                    skipped_reasons: Vec::new(),
                    failed_reasons: Vec::new(),
                });
                self.index.insert(key, self.counts.len() - 1);
                self.counts.len() - 1
            }
        };
        &mut self.counts[at]
    }

    /// The install has `count` records of the kind.
    pub fn found(&mut self, source: &str, kind: &str, count: usize) {
        self.entry(source, kind).found += count as u64;
    }

    pub fn imported(&mut self, source: &str, kind: &str) {
        self.entry(source, kind).imported += 1;
    }

    pub fn merged(&mut self, source: &str, kind: &str) {
        self.entry(source, kind).merged += 1;
    }

    /// A record the install did not change since it was imported was left as it is here.
    pub fn unchanged(&mut self, source: &str, kind: &str) {
        self.entry(source, kind).unchanged += 1;
    }

    /// A record the install did not change since it was imported was removed here, and stays so.
    pub fn left_removed(&mut self, source: &str, kind: &str, item: impl Into<String>) {
        let entry = self.entry(source, kind);
        entry.left_removed += 1;
        if entry.left_removed_items.len() < REASONS_KEPT {
            entry.left_removed_items.push(item.into());
        }
    }

    /// Counts records of a kind that stay removed, or stay as they are, because what they
    /// belong to does.
    pub fn left_with_theirs(&mut self, source: &str, kind: &str, removed: usize, unchanged: usize) {
        let entry = self.entry(source, kind);
        entry.left_removed += removed as u64;
        entry.unchanged += unchanged as u64;
    }

    /// A record that was left removed is made again after all, for one that needs it.
    pub fn back_again(&mut self, source: &str, kind: &str, item: &str) {
        let entry = self.entry(source, kind);
        entry.left_removed = entry.left_removed.saturating_sub(1);
        entry.left_removed_items.retain(|left| left != item);
        entry.imported += 1;
    }

    /// A record was brought up to date here because the install changed it since the last run.
    pub fn updated(&mut self, source: &str, kind: &str, item: impl Into<String>) {
        let entry = self.entry(source, kind);
        entry.updated += 1;
        if entry.updated_items.len() < REASONS_KEPT {
            entry.updated_items.push(item.into());
        }
    }

    pub fn skipped(&mut self, source: &str, kind: &str, item: impl Into<String>, reason: impl Into<String>) {
        let entry = self.entry(source, kind);
        entry.skipped += 1;
        if entry.skipped_reasons.len() < REASONS_KEPT {
            entry.skipped_reasons.push(Reason { item: item.into(), reason: reason.into() });
        }
    }

    pub fn failed(&mut self, source: &str, kind: &str, item: impl Into<String>, reason: impl Into<String>) {
        let entry = self.entry(source, kind);
        entry.failed += 1;
        if entry.failed_reasons.len() < REASONS_KEPT {
            entry.failed_reasons.push(Reason { item: item.into(), reason: reason.into() });
        }
    }

    pub fn unmapped(
        &mut self,
        source: &str,
        area: impl Into<String>,
        setting: impl Into<String>,
        value: Option<String>,
        reason: impl Into<String>,
    ) {
        let (area, setting) = (area.into(), setting.into());
        if self.unmapped.iter().any(|u| u.source == source && u.area == area && u.setting == setting) {
            return;
        }
        self.unmapped.push(UnmappedSetting {
            source: source.to_string(),
            area,
            setting,
            value: value.map(|v| shorten(&v, 300)),
            reason: reason.into(),
        });
    }

    /// Where the settings reported so far end, for [`Tally::take_back`].
    pub fn mark(&self) -> usize {
        self.unmapped.len()
    }

    /// Takes back what was reported since `mark` about how a record is kept here, when it could
    /// not be stored after all.
    pub fn take_back(&mut self, mark: usize) {
        self.unmapped.truncate(mark);
    }

    pub fn masked(&mut self, source: &str, area: impl Into<String>, field: impl Into<String>) {
        let (area, field) = (area.into(), field.into());
        if self.masked.iter().any(|m| m.source == source && m.area == area && m.field == field) {
            return;
        }
        self.masked.push(MaskedCredential { source: source.to_string(), area, field });
    }

    pub fn totals(&self) -> (u64, u64, u64, u64) {
        self.counts
            .iter()
            .fold((0, 0, 0, 0), |(i, m, s, f), c| (i + c.imported, m + c.merged, s + c.skipped, f + c.failed))
    }

    /// How many records were left as they are, and how many left removed.
    pub fn left_alone(&self) -> (u64, u64) {
        self.counts.iter().fold((0, 0), |(u, r), c| (u + c.unchanged, r + c.left_removed))
    }

    pub fn into_parts(self) -> (Vec<KindCount>, Vec<UnmappedSetting>, Vec<MaskedCredential>) {
        (self.counts, self.unmapped, self.masked)
    }
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// Text that cannot break a Markdown table.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// A section naming records of each install and kind, when there are any.
fn list<'a>(
    out: &mut String,
    heading: &str,
    about: &str,
    records: impl Iterator<Item = (&'a KindCount, u64, &'a Vec<String>)>,
) {
    let records: Vec<_> = records.filter(|(_, count, _)| *count > 0).collect();
    if records.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n## {heading}\n\n{about}\n");
    let _ = writeln!(out, "| Source | Kind | Count | Which |");
    let _ = writeln!(out, "|---|---|---:|---|");
    for (c, count, items) in records {
        let mut which = items.iter().map(|item| cell(item)).collect::<Vec<_>>().join(", ");
        let more = count.saturating_sub(items.len() as u64);
        if more > 0 && !items.is_empty() {
            which.push_str(&format!(" and {more} more"));
        }
        let _ = writeln!(out, "| {} | {} | {count} | {which} |", cell(&c.source), cell(&c.label));
    }
}

/// The report as Markdown.
pub fn markdown(report: &Report) -> String {
    let mut out = String::new();
    let kind = if report.dry_run { "Dry run" } else { "Import" };
    let _ = writeln!(out, "# Mediarr migration report\n");
    let _ = writeln!(out, "- **Run:** {kind}");
    let _ = writeln!(out, "- **Status:** {}", report.status);
    let _ = writeln!(out, "- **Started:** {}", report.started_at.to_rfc3339());
    if let Some(finished) = report.finished_at {
        let _ = writeln!(out, "- **Finished:** {}", finished.to_rfc3339());
    }
    if !report.message.is_empty() {
        let _ = writeln!(out, "- **Message:** {}", report.message);
    }
    let _ = writeln!(out, "\n## Sources\n");
    let _ = writeln!(out, "| Source | Read through | Version | Read | Message |");
    let _ = writeln!(out, "|---|---|---|---|---|");
    for source in &report.sources {
        let access = match source.access {
            crate::model::Access::Api => "API",
            crate::model::Access::Sqlite => "Database copy",
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            cell(&source.key),
            access,
            cell(source.version.as_deref().unwrap_or("")),
            if source.read { "yes" } else { "no" },
            cell(&source.message)
        );
    }
    let _ = writeln!(out, "\n## Counts\n");
    let _ = writeln!(
        out,
        "| Source | Kind | Found | Imported | Merged | Unchanged | Left removed | Skipped | Failed |"
    );
    let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|");
    for c in &report.counts {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(&c.source),
            cell(&c.label),
            c.found,
            c.imported,
            c.merged,
            c.unchanged,
            c.left_removed,
            c.skipped,
            c.failed
        );
    }
    list(
        &mut out,
        "Brought up to date",
        "These were changed at the install since the last import, so the change was taken over.",
        report.counts.iter().map(|c| (c, c.updated, &c.updated_items)),
    );
    list(
        &mut out,
        "Left removed",
        "These were removed in Mediarr and not changed at the install since the last import, so they were not \
         brought back. An import that overwrites (`--overwrite`) brings back all of them but requests, issues, \
         history and blocked releases.",
        report.counts.iter().map(|c| (c, c.left_removed, &c.left_removed_items)),
    );
    let with_reasons: Vec<&KindCount> = report
        .counts
        .iter()
        .filter(|c| !c.skipped_reasons.is_empty() || !c.failed_reasons.is_empty())
        .collect();
    if !with_reasons.is_empty() {
        let _ = writeln!(out, "\n## Skipped and failed\n");
        for c in with_reasons {
            let _ = writeln!(out, "### {} — {}\n", c.source, c.label);
            if !c.skipped_reasons.is_empty() {
                let _ = writeln!(out, "| Skipped | Why |");
                let _ = writeln!(out, "|---|---|");
                for r in &c.skipped_reasons {
                    let _ = writeln!(out, "| {} | {} |", cell(&r.item), cell(&r.reason));
                }
                if c.skipped as usize > c.skipped_reasons.len() {
                    let _ =
                        writeln!(out, "\n{} more not listed.", c.skipped as usize - c.skipped_reasons.len());
                }
                let _ = writeln!(out);
            }
            if !c.failed_reasons.is_empty() {
                let _ = writeln!(out, "| Failed | Why |");
                let _ = writeln!(out, "|---|---|");
                for r in &c.failed_reasons {
                    let _ = writeln!(out, "| {} | {} |", cell(&r.item), cell(&r.reason));
                }
                if c.failed as usize > c.failed_reasons.len() {
                    let _ =
                        writeln!(out, "\n{} more not listed.", c.failed as usize - c.failed_reasons.len());
                }
                let _ = writeln!(out);
            }
        }
    }
    if !report.unmapped.is_empty() {
        let _ = writeln!(out, "\n## Settings that could not be mapped\n");
        let _ = writeln!(out, "| Source | Where | Setting | Value | Why |");
        let _ = writeln!(out, "|---|---|---|---|---|");
        for u in &report.unmapped {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                cell(&u.source),
                cell(&u.area),
                cell(&u.setting),
                cell(u.value.as_deref().unwrap_or("")),
                cell(&u.reason)
            );
        }
    }
    if !report.masked.is_empty() {
        let _ = writeln!(out, "\n## Credentials to enter again\n");
        let _ = writeln!(
            out,
            "The source's API shows these as `********`, so they were not imported. Enter them in Mediarr. \
             A download client or import list that does not work without one was saved switched off.\n"
        );
        let _ = writeln!(out, "| Source | Where | Field |");
        let _ = writeln!(out, "|---|---|---|");
        for m in &report.masked {
            let _ = writeln!(out, "| {} | {} | {} |", cell(&m.source), cell(&m.area), cell(&m.field));
        }
    }
    out
}
