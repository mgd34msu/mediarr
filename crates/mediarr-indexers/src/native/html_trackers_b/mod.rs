//! Native indexers of this group: private trackers read from their HTML pages after a form
//! login.

mod baka_bt;
mod common;
mod hd_space;
mod immortal_seed;
mod libble;
mod pre_to_me;
mod revolution_tt;
mod shazbat;
mod speed_cd;
mod torrent_bytes;
mod xspeeds;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        revolution_tt::definition(),
        torrent_bytes::definition(),
        hd_space::definition(),
        immortal_seed::definition(),
        xspeeds::definition(),
        speed_cd::definition(),
        pre_to_me::definition(),
        libble::definition(),
        baka_bt::definition(),
        shazbat::definition(),
    ]
}
