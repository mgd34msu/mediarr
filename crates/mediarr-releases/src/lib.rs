//! The release pipeline shared by every media type.
//!
//! - [`kind`] is how a media type says what its releases are (films, episodes, music);
//! - [`quality`] and [`language`] are the catalogs releases are described in;
//! - [`parser`] reads a release title: quality, languages, group, and what it holds;
//! - [`profiles`] holds quality, release and delay profiles and quality definitions;
//! - [`custom_formats`] matches releases against the user's custom formats and scores them;
//! - [`decision`] decides, specification by specification, whether a release is wanted for a
//!   title, and ranks the wanted ones;
//! - [`naming`] builds file and folder names from the user's formats;
//! - [`store`] and [`service`] keep all of it in the database; [`extension`] attaches it to
//!   the core.
//!
//! Nothing here names a media type: a media type declares a [`kind::ReleasesUse`].

mod criteria;
pub mod custom_formats;
pub mod decision;
pub mod extension;
pub mod kind;
pub mod language;
pub mod naming;
pub mod parser;
pub mod pending;
pub mod profiles;
pub mod quality;
pub mod search;
pub mod service;
pub mod store;

pub use kind::{ReleaseKind, ReleasesUse};
