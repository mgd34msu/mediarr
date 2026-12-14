//! The words of a notification, said once for every target that sends text: its title, its
//! line of text and the pages it links to.

use mediarr_core::announce::{
    Announcement, AnnouncementKind, Body, DeleteReason, Image, ItemInfo, TitleInfo,
};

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

/// What items of a title a message is about, as upstream writes them: `1x01x02 - Pilot +
/// Second` for episodes of one season, the day an episode aired for a daily show, else the
/// items' names. Empty when the message is about the whole title.
pub fn items_text(items: &[ItemInfo]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).filter(|n| !n.trim().is_empty()).collect();
    let names = names.join(" + ");
    let numbered = items.iter().all(|i| i.number.is_some() && i.parent_number.is_some());
    let place = if numbered {
        let season = items[0].parent_number.unwrap_or(0);
        let numbers: String = items.iter().map(|i| format!("x{:02}", i.number.unwrap_or(0))).collect();
        format!("{season}{numbers}")
    } else if let Some(date) = items.iter().find_map(|i| i.date.as_deref()).filter(|_| items.len() == 1) {
        date.to_string()
    } else {
        String::new()
    };
    match (place.is_empty(), names.is_empty()) {
        (false, false) => format!("{place} - {names}"),
        (false, true) => place,
        (true, _) => names,
    }
}

/// The line of text of a release of some items of a title: `Name - 1x01 - Pilot [HDTV-720p]`;
/// of a whole title, the [`release_line`].
pub fn items_release_line(
    title: &TitleInfo,
    items: &[ItemInfo],
    quality: Option<&str>,
    version: i32,
) -> String {
    if items.is_empty() {
        return release_line(title, quality, version);
    }
    let mut text = format!("{} - {}", title.name, items_text(items));
    if let Some(quality) = quality {
        let proper = if version > 1 { " Proper" } else { "" };
        text.push_str(&format!(" [{quality}{proper}]"));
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
        Body::Grab { title, items, release } => (
            format!("{label} Grabbed"),
            items_release_line(title, items, release.quality.as_deref(), release.quality_version),
        ),
        Body::ReleaseGrab { release } => (
            "Release Grabbed".to_string(),
            match (&release.indexer, &release.download_client) {
                (Some(indexer), Some(client)) => {
                    format!("{} from {indexer}, sent to {client}", release.title)
                }
                (Some(indexer), None) => format!("{} from {indexer}", release.title),
                (None, Some(client)) => format!("{}, sent to {client}", release.title),
                (None, None) => release.title.clone(),
            },
        ),
        Body::Download { title, items, file, is_upgrade, .. } => (
            format!("{label} {}", if *is_upgrade { "Upgraded" } else { "Downloaded" }),
            items_release_line(title, items, file.quality.as_deref(), file.quality_version),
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
        Body::FileDelete { title, items, file, .. } => (
            format!("{label} File Deleted"),
            items_release_line(title, items, file.quality.as_deref(), file.quality_version),
        ),
        Body::HealthIssue { issue } => ("Health Check Failure".to_string(), issue.message.clone()),
        Body::HealthRestored { issue } => (
            "Health Check Restored".to_string(),
            format!("The following issue is now resolved: {}", issue.message),
        ),
        Body::ApplicationUpdate { message, .. } => ("Application Updated".to_string(), message.clone()),
        Body::ImportComplete { title, items, files, release, .. } => {
            let (quality, version) = match (release, files.first()) {
                (Some(release), _) if release.quality.is_some() => {
                    (release.quality.as_deref(), release.quality_version)
                }
                (_, Some(file)) => (file.quality.as_deref(), file.quality_version),
                _ => (None, 1),
            };
            ("Import Complete".to_string(), items_release_line(title, items, quality, version))
        }
        Body::ItemDelete { title, items, deleted_files, .. } => (
            format!("{} Deleted", item_label(items)),
            format!(
                "{} - {} - {}",
                title.name,
                items.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join(", "),
                deleted_text(usage, *deleted_files)
            ),
        ),
        Body::Retag { title, file, changes, .. } => (
            "Track File Tags Updated".to_string(),
            format!(
                "{} - {}: {}",
                title.name,
                file.relative_path,
                changes
                    .iter()
                    .map(|c| format!("{}: {} -> {}", c.field, c.old, c.new))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        ),
        Body::DownloadFailure { title, release, message, .. } => (
            "Download Failed".to_string(),
            match title {
                Some(title) => format!("{} - {}: {message}", title.name, release.title),
                None => format!("{}: {message}", release.title),
            },
        ),
        Body::ImportFailure { title, release, messages, source_path, .. } => (
            "Import Failed".to_string(),
            format!(
                "{}{}: {}",
                title.as_ref().map(|t| format!("{} - ", t.name)).unwrap_or_default(),
                release.as_ref().map(|r| r.title.clone()).unwrap_or_else(|| source_path.clone()),
                messages.join("; ")
            ),
        ),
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
        Body::Maintenance { source, subject, lines } => {
            let mut body = subject.clone();
            for line in lines.iter().take(20) {
                body.push('\n');
                body.push_str(line);
            }
            if lines.len() > 20 {
                body.push_str(&format!("\n… and {} more", lines.len() - 20));
            }
            (format!("Maintenance: {source}"), body)
        }
        Body::Request { notice } => (crate::request::title(notice), crate::request::text(notice)),
    };
    Note { kind, branded: format!("{} - {title}", app.name), title, body }
}

/// What the items an announcement is about are, by their kind: `Album`.
fn item_label(items: &[mediarr_core::announce::ItemInfo]) -> String {
    let kind = items.first().map(|i| i.kind.as_str()).unwrap_or("item");
    let mut chars = kind.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Item".into(),
    }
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
