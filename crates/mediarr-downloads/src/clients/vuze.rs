//! Vuze (Azureus), through the Transmission RPC protocol of its Web Remote plugin.
//!
//! Behaviour follows upstream `Download/Clients/Vuze`: everything as Transmission (see
//! [`super::transmission`]) except that Vuze has no labels, needs protocol version 14 or
//! later, names a torrent by the hash as it was given, and puts a torrent of several files in
//! a folder of its own.

use std::sync::Arc;

use serde_json::Value;

use super::transmission::{self, Flavor};
use super::{ClientKind, Context, DownloadClient, usual_host};
use crate::error::Result;
use crate::fields::{Field, Scope};
use crate::model::Protocol;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "vuze",
        name: "Vuze",
        protocol: Protocol::Torrent,
        description: "A BitTorrent client (formerly Azureus), reached through its Web Remote plugin.",
        info_url: "https://www.vuze.com/",
        fields: settings_fields,
        allowlist: mediarr_http::allowlist::services::transmission,
        service_url: super::usual_service_url,
        host: usual_host,
        build,
    }
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    transmission::fields_for(scopes, Flavor::Vuze)
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    transmission::build(context, settings, Flavor::Vuze)
}
