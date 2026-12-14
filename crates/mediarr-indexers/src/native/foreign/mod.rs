//! Native indexers of this group: trackers of Russian, Ukrainian, Norwegian, Brazilian and
//! Spanish sites, several in the windows-1251 encoding.

mod anidub;
mod animedia;
mod common;
mod norbits;
mod pornolab;
mod rutracker;
mod rutracker_categories;
mod shizaproject;
mod toloka;
mod uniotaku;
mod zonaq;

use super::NativeDefinition;

pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        rutracker::definition(),
        toloka::definition(),
        pornolab::definition(),
        norbits::definition(),
        anidub::definition(),
        animedia::definition(),
        uniotaku::definition(),
        zonaq::definition(),
        shizaproject::definition(),
    ]
}
