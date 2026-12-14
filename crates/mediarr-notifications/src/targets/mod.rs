//! Every kind of target, by the name it is stored under.

use crate::model::Kind;

pub mod accounts;
pub mod chat;
pub mod hooks;
pub mod media;
pub mod push;
pub mod services;

/// Every kind there is, in the order the interface offers them.
pub const KINDS: &[Kind] = &[
    push::APPRISE,
    chat::BARK,
    hooks::CUSTOM_SCRIPT,
    media::DISCORD,
    services::EMAIL,
    chat::GOOGLE_CHAT,
    push::GOTIFY,
    chat::HOME_ASSISTANT,
    push::JOIN,
    services::MAILGUN,
    chat::MASTODON,
    chat::MATRIX,
    chat::MATTERMOST,
    media::MEDIA_BROWSER,
    chat::TEAMS,
    hooks::NOTIFIARR,
    push::NTFY,
    media::PLEX,
    push::PROWL,
    services::PUSHBULLET,
    push::PUSHCUT,
    push::PUSHOVER,
    push::PUSHSAFER,
    chat::ROCKET_CHAT,
    services::SENDGRID,
    push::SIGNAL,
    push::SIMPLEPUSH,
    services::SLACK,
    media::SUBSONIC,
    media::SYNOLOGY,
    push::TELEGRAM,
    accounts::TRAKT,
    accounts::TWITTER,
    hooks::WEBHOOK,
    crate::webpush::WEBPUSH,
    media::XBMC,
];

/// `text` cut to at most `max` characters, with an ellipsis where it was cut.
pub fn cut_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn find(id: &str) -> Option<Kind> {
    KINDS.iter().find(|k| k.id == id).copied()
}
