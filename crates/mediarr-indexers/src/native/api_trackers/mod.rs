//! Native indexers of this group: trackers searched through JSON APIs of their own.

mod animebytes;
mod broadcasthenet;
mod common;
mod filelist;
mod hdbits;
mod myanonamouse;
mod passthepopcorn;
mod rarbg;
mod scenehd;
mod torrentpotato;
mod torrentsyndikat;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        animebytes::definition(),
        broadcasthenet::definition(),
        filelist::definition(),
        hdbits::definition(),
        myanonamouse::definition(),
        passthepopcorn::definition(),
        rarbg::definition(),
        scenehd::definition(),
        torrentpotato::definition(),
        torrentsyndikat::definition(),
    ]
}
