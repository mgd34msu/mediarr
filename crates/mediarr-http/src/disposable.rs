//! Services on this machine that exist only to be written to: the test bed and test servers.
//!
//! While the live environment file lists real services, a port on this machine that is neither
//! one of them nor declared here is not contacted at all: a real service can be reachable on
//! this machine through an address the file does not mention (a reverse proxy, a second
//! listener), and nothing but a declaration tells a throwaway service apart from it.
//!
//! Declarations come from tests, which call [`declare`] for the servers they start, and from
//! `MEDIARR_DISPOSABLE` (a comma-separated list of `127.0.0.1:port`) for a development server
//! pointed at the test bed. A declaration never overrides a guard: a port listed in the live
//! environment file stays read-only whatever is declared.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::RwLock;

pub(crate) const VARIABLE: &str = "MEDIARR_DISPOSABLE";

static DECLARED: RwLock<BTreeSet<u16>> = RwLock::new(BTreeSet::new());

/// Declares the service listening at `address` on this machine as disposable. Only loopback
/// addresses can be declared.
pub fn declare(address: SocketAddr) -> Result<(), String> {
    if !address.ip().is_loopback() {
        return Err(format!(
            "{address} is not a loopback address; only services on this machine can be disposable"
        ));
    }
    if address.port() == 0 {
        return Err("port 0 cannot be declared".to_string());
    }
    DECLARED.write().unwrap_or_else(|e| e.into_inner()).insert(address.port());
    Ok(())
}

pub(crate) fn is_declared(port: u16) -> bool {
    DECLARED.read().unwrap_or_else(|e| e.into_inner()).contains(&port)
}

/// Declares every address in a `MEDIARR_DISPOSABLE` value. The whole value is refused if any
/// part of it is not a loopback socket address.
pub(crate) fn declare_list(value: &str) -> Result<Vec<SocketAddr>, String> {
    let mut addresses = Vec::new();
    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let address: SocketAddr = part
            .parse()
            .map_err(|_| format!("{VARIABLE}: {part:?} is not an address like 127.0.0.1:8989"))?;
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err(format!("{VARIABLE}: {part} is not a loopback address with a port"));
        }
        addresses.push(address);
    }
    for address in &addresses {
        declare(*address)?;
    }
    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_addresses_can_be_declared() {
        assert!(declare("192.168.1.5:8989".parse().unwrap()).is_err());
        assert!(declare("0.0.0.0:8989".parse().unwrap()).is_err());
        assert!(declare("127.0.0.1:0".parse().unwrap()).is_err());
        assert!(!is_declared(8989));
        declare("127.0.0.1:61001".parse().unwrap()).unwrap();
        declare("[::1]:61002".parse().unwrap()).unwrap();
        assert!(is_declared(61001) && is_declared(61002));
    }

    #[test]
    fn a_list_is_taken_whole_or_not_at_all() {
        assert!(declare_list("127.0.0.1:61003, 10.0.0.5:61004").is_err());
        assert!(!is_declared(61003), "nothing is declared from a list with a bad entry");
        assert!(declare_list("127.0.0.1:61003,localhost:61005").is_err());
        assert_eq!(declare_list(" 127.0.0.1:61003 ,, [::1]:61006 ").unwrap().len(), 2);
        assert!(is_declared(61003) && is_declared(61006));
    }
}
