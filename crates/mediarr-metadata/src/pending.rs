//! Questions that are being asked at this moment. Whoever wants the answer to one of them
//! waits for it instead of asking the same thing again: a provider's rate limit is better
//! spent on something else, and a provider that fails to answer is waited for once.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use tokio::sync::OnceCell;

#[derive(Debug)]
pub(crate) struct Pending<T> {
    asked: Mutex<HashMap<String, Arc<OnceCell<T>>>>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self { asked: Mutex::new(HashMap::new()) }
    }
}

impl<T: Clone> Pending<T> {
    /// The answer to `question`, which is the one called `name`. It is polled only when
    /// nobody else is asking under that name. When the one who is asking gives up, one of
    /// those waiting asks in its place.
    pub(crate) async fn ask(&self, name: String, question: impl Future<Output = T>) -> T {
        let shared =
            self.asked.lock().unwrap_or_else(|e| e.into_inner()).entry(name.clone()).or_default().clone();
        let answer = shared.get_or_init(|| question).await.clone();
        // An answer is shared with those who were waiting for it, not with those who ask later.
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.get(&name).is_some_and(|known| Arc::ptr_eq(known, &shared)) {
            asked.remove(&name);
        }
        answer
    }
}
