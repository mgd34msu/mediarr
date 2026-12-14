//! The trackers built on the Gazelle base: how each presents itself, its categories and the
//! searches it takes.

use crate::indexer::IndexerInfo;
use crate::model::SearchParam as P;

use super::gazelle::Site;
use super::util::{category_map, private_info, set_categories};

/// How a Gazelle site presents itself.
pub(super) fn info(site: Site) -> IndexerInfo {
    match site {
        Site::AlphaRatio => alpha_ratio(),
        Site::BrokenStones => broken_stones(),
        Site::CGPeers => cg_peers(),
        Site::DesiGaane => desi_gaane(),
        Site::DicMusic => dic_music(),
        Site::SecretCinema => secret_cinema(),
        Site::GreatPosterWall => great_poster_wall(),
    }
}

fn alpha_ratio() -> IndexerInfo {
    let mut info = private_info(
        "AlphaRatio",
        "AlphaRatio(AR) is a Private Torrent Tracker for 0DAY / GENERAL",
        &["https://alpharatio.cc/"],
    );
    info.supports_pagination = true;
    info.capabilities.limits_default = Some(50);
    info.capabilities.limits_max = Some(50);
    info.capabilities.tv_search = vec![P::Q, P::Season, P::Ep];
    info.capabilities.movie_search = vec![P::Q];
    set_categories(
        &mut info,
        category_map(&[
            ("1", 5030, Some("TvSD")),
            ("2", 5040, Some("TvHD")),
            ("3", 5045, Some("TvUHD")),
            ("4", 5030, Some("TvDVDRip")),
            ("5", 5030, Some("TvPackSD")),
            ("6", 5040, Some("TvPackHD")),
            ("7", 5045, Some("TvPackUHD")),
            ("8", 2030, Some("MovieSD")),
            ("9", 2040, Some("MovieHD")),
            ("10", 2045, Some("MovieUHD")),
            ("11", 2030, Some("MoviePackSD")),
            ("12", 2040, Some("MoviePackHD")),
            ("13", 2045, Some("MoviePackUHD")),
            ("14", 6000, Some("MovieXXX")),
            ("15", 2050, Some("Bluray")),
            ("16", 5070, Some("AnimeSD")),
            ("17", 5070, Some("AnimeHD")),
            ("18", 4050, Some("GamesPC")),
            ("19", 1040, Some("GamesxBox")),
            ("20", 1180, Some("GamesPS")),
            ("21", 1030, Some("GamesNin")),
            ("22", 4010, Some("AppsWindows")),
            ("23", 4030, Some("AppsMAC")),
            ("24", 4010, Some("AppsLinux")),
            ("25", 4040, Some("AppsMobile")),
            ("26", 6000, Some("0dayXXX")),
            ("27", 7000, Some("eBook")),
            ("28", 3030, Some("AudioBook")),
            ("29", 3050, Some("Music")),
            ("30", 8000, Some("Misc")),
        ]),
    );
    info
}

fn broken_stones() -> IndexerInfo {
    let mut info = private_info(
        "BrokenStones",
        "Broken Stones is a Private site for MacOS and iOS APPS / GAMES",
        &["https://brokenstones.is/"],
    );
    set_categories(
        &mut info,
        category_map(&[
            ("1", 4030, Some("MacOS Apps")),
            ("2", 4030, Some("MacOS Games")),
            ("3", 4060, Some("iOS Apps")),
            ("4", 4060, Some("iOS Games")),
            ("5", 8000, Some("Graphics")),
            ("6", 3000, Some("Audio")),
            ("7", 8000, Some("Tutorials")),
            ("8", 8000, Some("Other")),
        ]),
    );
    info
}

fn cg_peers() -> IndexerInfo {
    let mut info = private_info(
        "CGPeers",
        "CGPeers is a Private Torrent Tracker for GRAPHICS SOFTWARE / TUTORIALS / ETC",
        &["https://cgpeers.to/"],
    );
    set_categories(
        &mut info,
        category_map(&[
            ("1", 4020, Some("Full Applications")),
            ("2", 4010, Some("Plugins")),
            ("3", 8000, Some("Tutorials")),
            ("4", 8000, Some("Models")),
            ("5", 8000, Some("Materials")),
            ("6", 8010, Some("Misc")),
            ("7", 8000, Some("GameDev")),
        ]),
    );
    info
}

fn desi_gaane() -> IndexerInfo {
    let mut info = private_info(
        "DesiGaane",
        "DesiGaane is a Private Torrent Tracker for DESI MUSIC",
        &["https://desigaane.rocks/"],
    );
    set_categories(&mut info, category_map(&[("1", 3000, Some("Music"))]));
    info
}

fn dic_music() -> IndexerInfo {
    let mut info = private_info(
        "DICMusic",
        "DICMusic is a CHINESE Private Torrent Tracker for MUSIC",
        &["https://dicmusic.com/"],
    );
    info.legacy_links = vec!["https://dicmusic.club/".into()];
    info.language = "zh-CN".into();
    info.capabilities.music_search = vec![P::Q, P::Album, P::Artist, P::Label, P::Year];
    set_categories(&mut info, category_map(&[("1", 3000, Some("Music")), ("2", 4000, Some("Applications"))]));
    info
}

fn secret_cinema() -> IndexerInfo {
    let mut info = private_info(
        "Secret Cinema",
        "Secret Cinema is a Private ratioless site for rare MOVIES.",
        &["https://secret-cinema.pw/"],
    );
    info.capabilities.movie_search = vec![P::Q, P::ImdbId];
    info.capabilities.music_search = vec![P::Q, P::Artist, P::Album, P::Label, P::Year];
    set_categories(&mut info, category_map(&[("1", 2000, Some("Movies")), ("2", 3000, Some("Music"))]));
    info
}

fn great_poster_wall() -> IndexerInfo {
    let mut info = private_info(
        "GreatPosterWall",
        "GreatPosterWall (GPW) is a CHINESE Private site for MOVIES",
        &["https://greatposterwall.com/"],
    );
    info.capabilities.movie_search = vec![P::Q, P::ImdbId];
    set_categories(&mut info, category_map(&[("1", 2000, Some("Movies 电影"))]));
    info
}
