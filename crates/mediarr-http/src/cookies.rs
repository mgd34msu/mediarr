//! The cookies of a client, and so the sessions it is signed in with.
//!
//! Every [`HttpClient`](crate::HttpClient) has one store. Its clones share it, and so do all
//! the transports it makes for itself: the direct one, the one through the general proxy, and
//! those that accept certificates they cannot verify. A session therefore outlives a change of
//! the proxy or of the certificate setting. Clients that must not see each other's sessions,
//! such as two accounts at one site, each need a store of their own
//! ([`HttpClient::with_own_cookies`](crate::HttpClient::with_own_cookies)).
//!
//! The store is in memory only and ends with the last client that uses it. Whoever wants a
//! session to outlive the process reads it with [`Cookies::header_for`], keeps it, and puts it
//! back with [`Cookies::put`].

use std::sync::Arc;

use reqwest::cookie::{CookieStore as _, Jar};
use url::Url;

/// A cookie store. Cheap to clone; clones are the same store.
#[derive(Clone, Default)]
pub struct Cookies(Arc<Jar>);

impl std::fmt::Debug for Cookies {
    /// Cookies are credentials, so none is shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cookies").finish_non_exhaustive()
    }
}

impl Cookies {
    /// An empty store nobody else uses.
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts cookies in, written as a `Cookie` header has them: `name=value; other=value`. They
    /// are sent to every page of the host of `url`, on any port, but not to its subdomains, and
    /// replace those of the same name that are kept for the whole host. Such a header says
    /// nothing of how long a cookie is good for, so they stay until the site replaces or ends
    /// them. Parts that are not a name with a value, or hold characters no header can carry,
    /// are left out.
    pub fn put(&self, url: &Url, header: &str) {
        for pair in header.split(';').map(str::trim) {
            let named = pair.split_once('=').is_some_and(|(name, _)| !name.trim().is_empty());
            if named && !pair.chars().any(char::is_control) {
                self.0.add_cookie_str(&format!("{pair}; Path=/"), url);
            }
        }
    }

    /// The cookies a request to `url` is sent with, written as its `Cookie` header; `None`
    /// when there are none. Cookies the site keeps for another host or another path are not
    /// among them, so ask with the address of a page that needs the session.
    ///
    /// A request that brings a `Cookie` header of its own is sent with that one alone, and
    /// nothing of the store.
    pub fn header_for(&self, url: &Url) -> Option<String> {
        String::from_utf8(self.0.cookies(url)?.as_bytes().to_vec()).ok()
    }

    /// The store as the transport takes it.
    pub(crate) fn jar(&self) -> Arc<Jar> {
        self.0.clone()
    }
}
