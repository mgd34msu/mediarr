//! Every kind of target, by the name it is stored under.

use crate::model::Kind;

pub mod accounts;
pub mod hooks;
pub mod media;
pub mod push;
pub mod services;

/// Every kind there is, in the order the interface offers them.
pub const KINDS: &[Kind] = &[
    push::APPRISE,
    hooks::CUSTOM_SCRIPT,
    media::DISCORD,
    services::EMAIL,
    push::GOTIFY,
    push::JOIN,
    services::MAILGUN,
    media::MEDIA_BROWSER,
    hooks::NOTIFIARR,
    push::NTFY,
    media::PLEX,
    push::PROWL,
    services::PUSHBULLET,
    push::PUSHCUT,
    push::PUSHOVER,
    push::PUSHSAFER,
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
    media::XBMC,
];

pub fn find(id: &str) -> Option<Kind> {
    KINDS.iter().find(|k| k.id == id).copied()
}
