//! Magnet links: built from an info hash for public trackers, and read back.

use crate::cardigann::template::url_encode;

/// Open trackers added to magnet links Mediarr builds, as Prowlarr adds them.
pub const TRACKERS: &[&str] = &[
    "http://tracker.opentrackr.org:1337/announce",
    "udp://tracker.auctor.tv:6969/announce",
    "udp://opentracker.i2p.rocks:6969/announce",
    "https://opentracker.i2p.rocks:443/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "http://tracker.openbittorrent.com:80/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://tracker.moeking.me:6969/announce",
    "udp://explodie.org:6969/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://uploads.gamecoast.net:6969/announce",
    "udp://tracker1.bt.moack.co.kr:80/announce",
    "udp://tracker.tiny-vps.com:6969/announce",
    "udp://tracker.theoks.net:6969/announce",
    "udp://tracker.skyts.net:6969/announce",
    "udp://tracker-udp.gbitt.info:80/announce",
    "udp://open.tracker.ink:6969/announce",
    "udp://movies.zsw.ca:6969/announce",
];

/// A v1 info hash in hexadecimal, from hexadecimal or base32.
pub fn normalize_hash(hash: &str) -> Option<String> {
    let hash = hash.trim();
    if hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(hash.to_ascii_uppercase());
    }
    if hash.len() == 32 {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut bits: u64 = 0;
        let mut count = 0;
        let mut out = Vec::with_capacity(20);
        for c in hash.to_ascii_uppercase().bytes() {
            let v = alphabet.iter().position(|a| *a == c)? as u64;
            bits = (bits << 5) | v;
            count += 5;
            if count >= 8 {
                count -= 8;
                out.push(((bits >> count) & 0xFF) as u8);
            }
        }
        return Some(out.iter().map(|b| format!("{b:02X}")).collect());
    }
    None
}

/// A magnet link for a public torrent: the hash, the name and the open trackers.
pub fn build_public(info_hash: &str, title: &str) -> Option<String> {
    let hash = normalize_hash(info_hash)?;
    let mut link = format!("magnet:?xt=urn:btih:{hash}");
    if !title.is_empty() {
        link.push_str("&dn=");
        link.push_str(&url_encode(title));
    }
    for tracker in TRACKERS {
        link.push_str("&tr=");
        link.push_str(&url_encode(tracker));
    }
    Some(link)
}

/// The info hash a magnet link names.
pub fn info_hash(magnet: &str) -> Option<String> {
    let xt = crate::parse_util::query_argument(magnet, "xt")?;
    xt.rsplit(':').next().map(str::to_string)
}

/// Whether text is a magnet link with a hash.
pub fn is_valid(magnet: &str) -> bool {
    magnet.starts_with("magnet:") && info_hash(magnet).and_then(|h| normalize_hash(&h)).is_some()
}
