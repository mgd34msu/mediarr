//! Native indexers of this group: public torrent search engines and anime sites, the generic
//! torrent RSS feed, and the Usenet search engines.

mod anidex;
mod binsearch;
mod common;
mod fanzub;
mod headphones;
mod knaben;
mod nzbindex;
mod rss_parser;
mod subsplease;
mod torrent_rss;
mod torrents_csv;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        anidex::definition(),
        binsearch::definition(),
        fanzub::definition(),
        headphones::definition(),
        knaben::definition(),
        nzbindex::definition(),
        subsplease::definition(),
        torrent_rss::definition(),
        torrents_csv::definition(),
    ]
}
