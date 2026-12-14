//! Private trackers searched through their HTML pages (TorrentDay through the JSON its page
//! loads): IPTorrents, TorrentDay, SceneTime, PiXELHD and BIT-HDTV with a browser cookie,
//! FunFile and HD-Torrents with a user name and password.

mod bithdtv;
mod common;
mod funfile;
mod hdtorrents;
mod iptorrents;
mod pixelhd;
mod scenetime;
mod torrentday;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        iptorrents::definition(),
        torrentday::definition(),
        scenetime::definition(),
        pixelhd::definition(),
        bithdtv::definition(),
        funfile::definition(),
        hdtorrents::definition(),
    ]
}
