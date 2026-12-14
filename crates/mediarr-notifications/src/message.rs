//! The words of a notification, said once for every target that sends text: its title, its
//! line of text and the pages it links to.

use mediarr_core::announce::{Announcement, AnnouncementKind, Body, DeleteReason, Image, TitleInfo};

use crate::model::AppInfo;
use crate::usage::NotificationUse;

/// What a message says.
#[derive(Debug, Clone)]
pub struct Note {
    pub kind: AnnouncementKind,
    /// `Movie Grabbed`.
    pub title: String,
    /// `Mediarr - Movie Grabbed`.
    pub branded: String,
    /// The line of text.
    pub body: String,
}

/// The first picture of `kind`, as the provider serves it.
pub fn image<'a>(title: &'a TitleInfo, kind: &str) -> Option<&'a str> {
    title.images.iter().find(|i: &&Image| i.kind.eq_ignore_ascii_case(kind)).map(|i| i.url.as_str())
}

pub fn poster(title: &TitleInfo) -> Option<&str> {
    image(title, "poster")
}

/// The title as people write it: `Name (Year)`.
pub fn headline(title: &TitleInfo) -> String {
    match title.year {
        Some(year) if year > 0 => format!("{} ({year})", title.name),
        _ => title.name.clone(),
    }
}

/// `Name (Year) [Quality Proper] https://www.imdb.com/title/tt0/`, the line of text of
/// everything that has to do with a release of a title.
pub fn release_line(title: &TitleInfo, quality: Option<&str>, version: i32) -> String {
    let mut text = headline(title);
    if let Some(quality) = quality {
        let proper = if version > 1 { " Proper" } else { "" };
        text.push_str(&format!(" [{quality}{proper}]"));
    }
    if let Some(imdb) = title.links.get("imdb").filter(|id| !id.is_empty()) {
        text.push_str(&format!(" https://www.imdb.com/title/{imdb}/"));
    }
    text
}

/// What is said about a title that was removed.
pub fn deleted_text(usage: &NotificationUse, files: bool) -> String {
    if files {
        format!("{} removed and all files were deleted", usage.label)
    } else {
        format!("{} removed, files were not deleted", usage.label)
    }
}

/// The pages of `title` that the chosen links name, as (label, address).
pub fn links(title: &TitleInfo, usage: &NotificationUse, chosen: &[String]) -> Vec<(String, String)> {
    usage
        .links
        .iter()
        .filter(|template| chosen.iter().any(|c| c == template.id))
        .filter_map(|template| {
            let id = title.links.get(template.source).filter(|id| !id.is_empty() && id.as_str() != "0")?;
            Some((template.label.to_string(), template.url.replace("{}", id)))
        })
        .collect()
}

/// The address of a title's page at the first provider the media type links to.
pub fn page(title: &TitleInfo, usage: &NotificationUse) -> Option<String> {
    usage.links.iter().find_map(|template| {
        let id = title.links.get(template.source).filter(|id| !id.is_empty() && id.as_str() != "0")?;
        Some(template.url.replace("{}", id))
    })
}

/// A size in bytes as people read it.
pub fn size_text(bytes: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// `Name (Year) S01E02` (or the title alone): what a subtitle was written for, as Bazarr
/// words it.
pub fn subtitle_subject(title: &TitleInfo, items: &[mediarr_core::announce::ItemInfo]) -> String {
    let mut text = headline(title);
    let numbered: Vec<String> = items
        .iter()
        .filter_map(|i| match (i.parent_number, i.number) {
            (Some(s), Some(e)) => Some(format!("S{s:02}E{e:02}")),
            (None, Some(e)) => Some(format!("E{e:02}")),
            _ => None,
        })
        .collect();
    if !numbered.is_empty() {
        text.push(' ');
        text.push_str(&numbered.join("-"));
    }
    text
}

/// What the announcement says for a target that sends text.
pub fn describe(announcement: &Announcement, usage: &NotificationUse, app: &AppInfo) -> Note {
    let kind = announcement.kind();
    let label = usage.label;
    let (title, body) = match &announcement.body {
        Body::Grab { title, release, .. } => (
            format!("{label} Grabbed"),
            release_line(title, release.quality.as_deref(), release.quality_version),
        ),
        Body::Download { title, file, is_upgrade, .. } => (
            format!("{label} {}", if *is_upgrade { "Upgraded" } else { "Downloaded" }),
            release_line(title, file.quality.as_deref(), file.quality_version),
        ),
        Body::Rename { title, files } => (
            format!("{label} Renamed"),
            format!(
                "{}: {}",
                headline(title),
                files
                    .iter()
                    .map(|f| format!("{} renamed to {}", f.previous_relative_path, f.file.relative_path))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        ),
        Body::TitleAdded { title } => (format!("{label} Added"), format!("{} added to library", title.name)),
        Body::TitleDelete { title, deleted_files, .. } => {
            (format!("{label} Deleted"), format!("{} - {}", title.name, deleted_text(usage, *deleted_files)))
        }
        Body::FileDelete { title, file, .. } => (
            format!("{label} File Deleted"),
            release_line(title, file.quality.as_deref(), file.quality_version),
        ),
        Body::HealthIssue { issue } => ("Health Check Failure".to_string(), issue.message.clone()),
        Body::HealthRestored { issue } => (
            "Health Check Restored".to_string(),
            format!("The following issue is now resolved: {}", issue.message),
        ),
        Body::ApplicationUpdate { message, .. } => ("Application Updated".to_string(), message.clone()),
        Body::ManualInteractionRequired { title, release, .. } => (
            "Manual Interaction".to_string(),
            match title {
                Some(title) => release_line(title, release.quality.as_deref(), release.quality_version),
                None => release.title.clone(),
            },
        ),
        Body::SubtitleDownload { title, items, subtitle } => (
            "Subtitle Downloaded".to_string(),
            format!("{} : {}", subtitle_subject(title, items), subtitle.message),
        ),
    };
    Note { kind, branded: format!("{} - {title}", app.name), title, body }
}

/// The reason a file was deleted, as upstream writes it.
pub fn reason_text(reason: DeleteReason) -> &'static str {
    match reason {
        DeleteReason::Manual => "Manual",
        DeleteReason::MissingFromDisk => "MissingFromDisk",
        DeleteReason::Upgrade => "Upgrade",
        DeleteReason::NoLinkedEpisodes => "NoLinkedEpisodes",
        DeleteReason::ManualOverride => "ManualOverride",
    }
}

/// The title an announcement is about, when it is about one.
pub fn title_of(announcement: &Announcement) -> Option<&TitleInfo> {
    announcement.title()
}

/// One line for an issue's level.
pub fn level_text(level: &str) -> String {
    let mut chars = level.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
