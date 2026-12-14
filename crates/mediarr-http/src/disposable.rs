//! Services on this machine that exist only to be written to: the test bed and test servers.
//!
//! While the live environment file lists real services, a port on this machine that is neither
//! one of them nor declared here is not contacted at all: a real service can be reachable on
//! this machine through an address the file does not mention (a reverse proxy, a second
//! listener), and nothing but a declaration tells a throwaway service apart from it.
//!
//! # Only tests can declare
//!
//! Declaring is a switch for tests. `declare` and the `MEDIARR_DISPOSABLE` environment
//! variable (a comma-separated list of `127.0.0.1:port`) exist only in a build with the
//! `disposable` feature, which only `[dev-dependencies]` turn on, and in this crate's own unit
//! tests. A build of the application has neither: there the variable is ignored and no port is
//! ever declared.
//!
//! # A declaration lasts as long as its holder
//!
//! `declare` returns a `Declared` value; the port is open for as long as that value is
//! held and closed again when it is dropped. A test declares the server it started and holds
//! the value beside it, declared after the server so that it is dropped first: the operating
//! system hands a freed port to the next server that asks, and a declaration that outlived its
//! server would then open that one. Declarations from the environment variable are held for
//! the life of the process.
//!
//! # What a declaration cannot do
//!
//! A declaration never overrides a guard. A port listed in the live environment file stays
//! read-only whatever is declared, and while one of the listed services runs on this machine
//! no port of this machine is opened by a declaration at all: `declare` refuses where that
//! is known when it is called, and the policy ignores the declaration where it only becomes
//! known by looking up a name.

/// Whether this build can declare disposable services at all.
pub const fn available() -> bool {
    cfg!(any(test, feature = "disposable"))
}

#[cfg(any(test, feature = "disposable"))]
pub use switch::{Declared, declare};
#[cfg(any(test, feature = "disposable"))]
pub(crate) use switch::{VARIABLE, declare_list, is_declared};

/// Without the test switch nothing is ever declared.
#[cfg(not(any(test, feature = "disposable")))]
pub(crate) fn is_declared(_port: u16) -> bool {
    false
}

/// The name of the variable, to say that it is ignored.
#[cfg(not(any(test, feature = "disposable")))]
pub(crate) const VARIABLE: &str = "MEDIARR_DISPOSABLE";

#[cfg(any(test, feature = "disposable"))]
mod switch {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::sync::Mutex;

    use crate::policy::Policy;

    pub(crate) const VARIABLE: &str = "MEDIARR_DISPOSABLE";

    /// Ports declared right now, with the number of holders of each.
    static DECLARED: Mutex<BTreeMap<u16, usize>> = Mutex::new(BTreeMap::new());
    /// Declarations from the environment: held until the process ends.
    static FROM_ENVIRONMENT: Mutex<Vec<Declared>> = Mutex::new(Vec::new());

    /// A declaration in force. Dropping it withdraws the declaration.
    #[derive(Debug)]
    #[must_use = "the port is only open while this value is held"]
    pub struct Declared {
        port: u16,
    }

    impl Declared {
        pub fn port(&self) -> u16 {
            self.port
        }
    }

    impl Drop for Declared {
        fn drop(&mut self) {
            let mut declared = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(holders) = declared.get_mut(&self.port) {
                *holders -= 1;
                if *holders == 0 {
                    declared.remove(&self.port);
                }
            }
        }
    }

    /// Declares the service listening at `address` on this machine as disposable, for as long
    /// as the returned value is held. Only loopback addresses can be declared, and none while
    /// one of the user's real services is known to run on this machine.
    pub fn declare(address: SocketAddr) -> Result<Declared, String> {
        match crate::ambient::get() {
            Ok(live) => declare_beside(address, live.as_ref().map(|l| &l.policy)),
            Err(e) => Err(format!("the live environment file cannot be used, so nothing is declared: {e}")),
        }
    }

    /// As [`declare`], with the real services given instead of taken from the process.
    pub(crate) fn declare_beside(address: SocketAddr, live: Option<&Policy>) -> Result<Declared, String> {
        if !address.ip().is_loopback() {
            return Err(format!(
                "{address} is not a loopback address; only services on this machine can be disposable"
            ));
        }
        if address.port() == 0 {
            return Err("port 0 cannot be declared".to_string());
        }
        if let Some(service) = live.and_then(Policy::live_service_known_here) {
            return Err(format!(
                "{service}, a real service from the live environment file, runs on this machine: no port of it can be declared disposable"
            ));
        }
        *DECLARED.lock().unwrap_or_else(|e| e.into_inner()).entry(address.port()).or_insert(0) += 1;
        Ok(Declared { port: address.port() })
    }

    pub(crate) fn is_declared(port: u16) -> bool {
        DECLARED.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&port)
    }

    /// Declares every address in a `MEDIARR_DISPOSABLE` value, for the life of the process.
    /// The whole value is refused if any part of it cannot be declared.
    pub(crate) fn declare_list(value: &str, live: Option<&Policy>) -> Result<Vec<SocketAddr>, String> {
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
        let mut held = Vec::new();
        for address in &addresses {
            held.push(declare_beside(*address, live).map_err(|e| format!("{VARIABLE}: {e}"))?);
        }
        FROM_ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner()).extend(held);
        Ok(addresses)
    }
}

