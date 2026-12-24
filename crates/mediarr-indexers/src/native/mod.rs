//! The indexers Prowlarr implements in code rather than as Cardigann definitions: trackers with
//! APIs of their own, sites whose pages need more than selectors, and the generic Usenet and RSS
//! sources.
//!
//! Each one is a [`NativeDefinition`]: how it presents itself, the settings it asks for, and how
//! it is built from those settings. The service adds the fields every indexer has (the site
//! address chosen from the indexer's links, limits, seeding) on its own.

mod api_trackers;
mod avistaz_family;
mod foreign;
mod gazelle_family;
mod generic;
mod html_trackers_a;
mod html_trackers_b;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use serde_json::Value as Json;

use crate::indexer::{Indexer, IndexerError, IndexerInfo, SessionUpdate};
use crate::service::{FieldValue, SchemaField};

/// An indexer implemented in code.
#[derive(Clone, Copy)]
pub struct NativeDefinition {
    /// The implementation name indexers are stored under, as Prowlarr names it (`AnimeBytes`).
    pub implementation: &'static str,
    /// How the indexer presents itself: name, links, protocol, privacy, capabilities.
    pub info: fn() -> IndexerInfo,
    /// The settings the indexer asks for, beyond the ones every indexer has.
    pub fields: fn() -> Vec<SchemaField>,
    /// Problems with a set of settings, as `(field, message)`.
    pub validate: fn(&NativeSettings) -> Vec<(String, String)>,
    /// Builds the indexer from its settings.
    pub build: fn(NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError>,
}

impl std::fmt::Debug for NativeDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeDefinition")
            .field("implementation", &self.implementation)
            .finish_non_exhaustive()
    }
}

/// What a login leaves for the indexer's record: no cookies, not even those of an earlier login,
/// so that the ones the client keeps are sent. The answers of a login do not show all of them: a
/// site does not set again a cookie it was sent, and those a redirect sets are not seen here.
/// Stored cookies are sent in place of the client's, so a part of them would hide the rest.
fn session_in_client() -> SessionUpdate {
    SessionUpdate { cookies: Some(None) }
}

/// The settings a native indexer was saved with.
#[derive(Debug, Clone, Default)]
pub struct NativeSettings {
    values: HashMap<String, Json>,
    /// The site address chosen, always ending in `/`.
    pub base_url: String,
}

impl NativeSettings {
    /// Settings from stored field values; the site address falls back to the first of the
    /// indexer's links.
    pub fn new(fields: &[FieldValue], links: &[String]) -> Self {
        let values: HashMap<String, Json> =
            fields.iter().map(|f| (f.name.clone(), f.value.clone())).collect();
        let chosen = values
            .get("baseUrl")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| links.first().cloned())
            .unwrap_or_default();
        let base_url = if chosen.is_empty() || chosen.ends_with('/') { chosen } else { format!("{chosen}/") };
        Self { values, base_url }
    }

    /// A setting as text, empty when it is not set.
    pub fn text(&self, name: &str) -> String {
        self.opt_text(name).unwrap_or_default()
    }

    /// A setting as trimmed text, when it is set and not blank.
    pub fn opt_text(&self, name: &str) -> Option<String> {
        match self.values.get(name)? {
            Json::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Json::Number(n) => Some(n.to_string()),
            Json::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// A checkbox setting.
    pub fn bool(&self, name: &str) -> bool {
        match self.values.get(name) {
            Some(Json::Bool(b)) => *b,
            Some(Json::String(s)) => {
                s.eq_ignore_ascii_case("true") || s == "1" || s.eq_ignore_ascii_case("on")
            }
            Some(Json::Number(n)) => n.as_i64().is_some_and(|n| n != 0),
            _ => false,
        }
    }

    /// A checkbox setting with a default for when it was never saved.
    pub fn bool_or(&self, name: &str, default: bool) -> bool {
        if self.values.get(name).is_none_or(Json::is_null) { default } else { self.bool(name) }
    }

    /// A whole-number setting.
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.values.get(name)? {
            Json::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Json::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    /// A number setting.
    pub fn float(&self, name: &str) -> Option<f64> {
        match self.values.get(name)? {
            Json::Number(n) => n.as_f64(),
            Json::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    /// A `multiselect` setting: the option values chosen.
    pub fn list(&self, name: &str) -> Vec<String> {
        match self.values.get(name) {
            Some(Json::Array(items)) => items
                .iter()
                .filter_map(|v| match v {
                    Json::String(s) => Some(s.clone()),
                    Json::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect(),
            Some(Json::String(s)) if !s.trim().is_empty() => {
                s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The site address joined with a path (which may start with `/`).
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path.trim_start_matches('/'))
    }
}

/// Problems for settings that must not be blank, as `(field, message)`.
pub fn required(settings: &NativeSettings, names: &[(&str, &str)]) -> Vec<(String, String)> {
    names
        .iter()
        .filter(|(name, _)| settings.opt_text(name).is_none())
        .map(|(name, label)| ((*name).to_string(), format!("{label} is required")))
        .collect()
}

/// A validation that finds nothing wrong.
pub fn no_validation(_: &NativeSettings) -> Vec<(String, String)> {
    Vec::new()
}

/// Native indexers upstream marks obsolete: they keep working where they were added, are not
/// offered for adding, and the outdated-definition health check names them.
pub const OBSOLETE: &[&str] = &[
    "Animedia",
    "BinSearch",
    "CGPeers",
    "FunFile",
    "HDSpace",
    "PornoLab",
    "Rarbg",
    "SceneTime",
    "Shizaproject",
    "Xthor",
    "ZonaQ",
];

/// Whether a native implementation is obsolete.
pub fn is_obsolete(implementation: &str) -> bool {
    OBSOLETE.contains(&implementation)
}

/// Every native indexer.
pub fn all() -> &'static [NativeDefinition] {
    static ALL: LazyLock<Vec<NativeDefinition>> = LazyLock::new(|| {
        let mut out = Vec::new();
        out.extend(api_trackers::definitions());
        out.extend(avistaz_family::definitions());
        out.extend(foreign::definitions());
        out.extend(gazelle_family::definitions());
        out.extend(generic::definitions());
        out.extend(html_trackers_a::definitions());
        out.extend(html_trackers_b::definitions());
        out.sort_by_key(|d| d.implementation.to_ascii_lowercase());
        out
    });
    &ALL
}

/// The native indexer of an implementation name.
pub fn find(implementation: &str) -> Option<&'static NativeDefinition> {
    all().iter().find(|d| d.implementation == implementation)
}
