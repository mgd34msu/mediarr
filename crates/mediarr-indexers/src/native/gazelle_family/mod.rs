//! Native indexers of this group: the Gazelle trackers (Prowlarr's `GazelleBase` and the sites
//! on it), the Gazelle music trackers searched by API key (Orpheus, Redacted), GazelleGames and
//! Nebulance.

mod gazelle;
mod gazelle_games;
mod great_poster_wall;
mod music_api;
mod nebulance;
mod secret_cinema;
mod sites;
mod util;

use gazelle::Site;
use music_api::Tracker;

use super::{NativeDefinition, no_validation};

/// A definition of a site on the Gazelle base.
macro_rules! gazelle_site {
    ($implementation:literal, $site:expr) => {
        NativeDefinition {
            implementation: $implementation,
            info: || sites::info($site),
            fields: || gazelle::fields($site),
            validate: |s| gazelle::validate($site, s),
            build: |s| gazelle::build($site, s),
        }
    };
}

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        gazelle_site!("AlphaRatio", Site::AlphaRatio),
        gazelle_site!("BrokenStones", Site::BrokenStones),
        gazelle_site!("CGPeers", Site::CGPeers),
        gazelle_site!("DesiGaane", Site::DesiGaane),
        gazelle_site!("DICMusic", Site::DicMusic),
        gazelle_site!("SecretCinema", Site::SecretCinema),
        gazelle_site!("GreatPosterWall", Site::GreatPosterWall),
        NativeDefinition {
            implementation: "Orpheus",
            info: || music_api::info(Tracker::Orpheus),
            fields: || music_api::fields(Tracker::Orpheus),
            validate: music_api::validate,
            build: |s| music_api::build(Tracker::Orpheus, s),
        },
        NativeDefinition {
            implementation: "Redacted",
            info: || music_api::info(Tracker::Redacted),
            fields: || music_api::fields(Tracker::Redacted),
            validate: music_api::validate,
            build: |s| music_api::build(Tracker::Redacted, s),
        },
        NativeDefinition {
            implementation: "GazelleGames",
            info: gazelle_games::info,
            fields: gazelle_games::fields,
            validate: gazelle_games::validate,
            build: gazelle_games::build,
        },
        NativeDefinition {
            implementation: "Nebulance",
            info: nebulance::info,
            fields: nebulance::fields,
            validate: no_validation,
            build: nebulance::build,
        },
    ]
}
