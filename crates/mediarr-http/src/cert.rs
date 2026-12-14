//! How strictly the certificates of HTTPS servers are checked, for the whole process.
//!
//! The application's host settings choose it; every client reads it when a request leaves,
//! so a change applies to the next request without building any client again.

use std::net::IpAddr;
use std::sync::atomic::{AtomicU8, Ordering};

/// Whether the certificate of an HTTPS server must be valid.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum CertificateValidation {
    /// Every certificate must be valid.
    #[default]
    Enabled,
    /// Servers on this machine or a private network may have any certificate.
    DisabledForLocalAddresses,
    /// No certificate is checked.
    Disabled,
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// Sets how certificates are checked from the next request on.
pub fn set_certificate_validation(mode: CertificateValidation) {
    let value = match mode {
        CertificateValidation::Enabled => 0,
        CertificateValidation::DisabledForLocalAddresses => 1,
        CertificateValidation::Disabled => 2,
    };
    MODE.store(value, Ordering::Relaxed);
}

/// How certificates are checked now.
pub fn certificate_validation() -> CertificateValidation {
    match MODE.load(Ordering::Relaxed) {
        1 => CertificateValidation::DisabledForLocalAddresses,
        2 => CertificateValidation::Disabled,
        _ => CertificateValidation::Enabled,
    }
}

/// Whether an address is on this machine or a private network.
pub fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local(IpAddr::V4(v4)),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
    }
}
