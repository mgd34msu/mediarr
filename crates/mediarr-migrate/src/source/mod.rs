//! The installs data is read from, and everything read from one of them.
//!
//! An install is read either over its HTTP API, with GET requests only, through a client that
//! guards it as one of the user's real services ([`mediarr_http::HttpClient::for_import_sources`]),
//! or from a copy of its database file, opened read-only ([`mediarr_db::SourceDb`]). Both ways
//! end in the same [`SourceData`]: lists of records in the shape of the API's resources.

pub mod http;
pub mod sqlite;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

use crate::model::{Access, SourceApp, SourceView};

/// An install of a plan, with what is needed to read it.
#[derive(Debug, Clone)]
pub struct Source {
    pub app: SourceApp,
    pub instance: String,
    /// `app-instance`, how the report names it.
    pub key: String,
    pub url: Option<String>,
    pub api_key: Option<String>,
    pub sqlite: Option<PathBuf>,
    pub live_env: Option<String>,
}

impl Source {
    pub fn access(&self) -> Access {
        if self.sqlite.is_some() { Access::Sqlite } else { Access::Api }
    }

    /// The label its guard carries in the record of requests.
    pub fn guard_label(&self) -> String {
        format!("IMPORT_{}", self.key.to_ascii_uppercase().replace('-', "_"))
    }

    pub fn view(&self) -> SourceView {
        SourceView {
            key: self.key.clone(),
            app: self.app,
            instance: self.instance.clone(),
            access: self.access(),
            address: self
                .url
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .map(|u| mediarr_http::audit::redact(&u)),
            sqlite_path: self.sqlite.as_ref().map(|p| p.display().to_string()),
            live_env: self.live_env.clone(),
            has_api_key: self.api_key.as_deref().is_some_and(|k| !k.is_empty()),
        }
    }

    /// Whether this install is the default one of its application.
    pub fn is_default_instance(&self) -> bool {
        self.instance == crate::model::DEFAULT_INSTANCE
    }
}

/// Everything read from one install.
#[derive(Debug, Clone, Default)]
pub struct SourceData {
    pub key: String,
    pub app: Option<SourceApp>,
    pub instance: String,
    /// What the install says about itself.
    pub version: Option<String>,
    /// Whether it was read from a copy of its database, which says nothing of settings that were
    /// never changed.
    pub from_database: bool,
    /// Records by kind, in the shape of the API's resources.
    pub lists: BTreeMap<&'static str, Vec<Value>>,
    /// Single documents by kind: naming, media management, settings.
    pub objects: BTreeMap<&'static str, Value>,
    /// What could not be read, by kind.
    pub problems: Vec<(String, String)>,
    /// Settings that exist at the install but cannot be read the way it was read.
    pub unreadable: Vec<(String, String)>,
    /// The titles, by id, whose episodes, albums, tracks or files could not be read, and why.
    /// Nothing of these is in `lists` but the title itself.
    pub incomplete: BTreeMap<i64, String>,
}

impl SourceData {
    pub fn list(&self, kind: &str) -> &[Value] {
        self.lists.get(kind).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn object(&self, kind: &str) -> Option<&Value> {
        self.objects.get(kind)
    }

    pub fn put(&mut self, kind: &'static str, records: Vec<Value>) {
        self.lists.entry(kind).or_default().extend(records);
    }

    pub fn set(&mut self, kind: &'static str, value: Value) {
        self.objects.insert(kind, value);
    }

    pub fn problem(&mut self, kind: &str, message: impl Into<String>) {
        self.problems.push((kind.to_string(), message.into()));
    }
}

/// Builds the instance name from what the user wrote: letters, digits and `-`, lower case.
pub fn instance_name(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(crate::model::DEFAULT_INSTANCE);
    if raw.len() > 60 || !raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!(
            "the instance name {raw:?} must be at most 60 letters, digits, '-' and '_' (such as 4k or anime)"
        ));
    }
    Ok(raw.to_ascii_lowercase().replace('_', "-"))
}

/// The key the report uses for an install.
pub fn key_of(app: SourceApp, instance: &str) -> String {
    if instance == crate::model::DEFAULT_INSTANCE {
        app.as_str().to_string()
    } else {
        format!("{}-{}", app.as_str(), instance)
    }
}

/// The key of an install from the application's name and the instance.
pub fn key_of_raw(app: &str, instance: &str) -> String {
    if instance == crate::model::DEFAULT_INSTANCE { app.to_string() } else { format!("{app}-{instance}") }
}
