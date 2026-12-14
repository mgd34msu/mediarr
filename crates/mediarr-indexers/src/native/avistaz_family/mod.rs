//! Native indexers of this group: the AvistaZ network (AnimeZ, AvistaZ, CinemaZ, ExoticaZ,
//! PrivateHD), the SpeedApp sites (SpeedApp.io, RetroFlix), BeyondHD, M-Team - TP and Xthor.

mod avistaz;
mod beyondhd;
mod common;
mod mteamtp;
mod speedapp;
mod xthor;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    let mut out = avistaz::definitions();
    out.extend(speedapp::definitions());
    out.push(beyondhd::definition());
    out.push(mteamtp::definition());
    out.push(xthor::definition());
    out
}
