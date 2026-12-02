//! A one-time message for the next page (decision 63), in a sealed cookie of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sofie_core::{Result, unpoisoned};
use sofie_db::Resolve;

use crate::{Area, RequestContext};

const PURPOSE: &str = "flash";
/// Long enough for the redirect it travels with, short enough not to greet a later visit.
pub(crate) const MAX_AGE_SECONDS: i64 = 300;

/// Shown once by the next full page, written only once the action has committed.
pub struct Flash {
    left: Arc<Mutex<Option<String>>>,
}

impl Flash {
    pub fn set(&self, message: impl Into<String>) {
        *unpoisoned::lock(&self.left) = Some(message.into());
    }
}

impl<A: Area> Resolve<RequestContext<A>> for Flash {
    fn resolve(context: &mut RequestContext<A>) -> impl Future<Output = Result<Self>> + Send {
        std::future::ready(Ok(Self {
            left: context.session().flash().left(),
        }))
    }
}

#[derive(Clone, Default)]
pub(crate) struct RequestFlash {
    brought: Option<Arc<str>>,
    shown: Arc<AtomicBool>,
    left: Arc<Mutex<Option<String>>>,
}

impl RequestFlash {
    pub(crate) fn opened(keys: &sofie_auth::SigningKeys, sealed: Option<&str>) -> Self {
        let brought = sealed
            .and_then(|sealed| keys.open_value(PURPOSE, sealed))
            .and_then(|plain| String::from_utf8(plain).ok())
            .map(Arc::from);
        Self {
            brought,
            ..Self::default()
        }
    }

    pub(crate) fn take_brought(&self) -> Option<Arc<str>> {
        let brought = self.brought.clone()?;
        self.shown.store(true, Ordering::Relaxed);
        Some(brought)
    }

    pub(crate) fn brought(&self) -> bool {
        self.brought.is_some()
    }

    fn left(&self) -> Arc<Mutex<Option<String>>> {
        Arc::clone(&self.left)
    }

    /// The cookie's new sealed value, an empty one to clear it, or nothing to change.
    pub(crate) fn cookie_value(
        &self,
        keys: &sofie_auth::SigningKeys,
        committed: bool,
    ) -> Result<Option<String>> {
        let left = unpoisoned::lock(&self.left).take().filter(|_| committed);
        if let Some(message) = left {
            return keys.seal_value(PURPOSE, message.as_bytes()).map(Some);
        }
        Ok(self.shown.load(Ordering::Relaxed).then(String::new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_left_by_a_committed_action_opens_on_the_next_request() {
        let keys = sofie_auth::SigningKeys::generate().unwrap();
        let first = RequestFlash::default();
        *unpoisoned::lock(&first.left()) = Some("Saved.".to_owned());

        let sealed = first.cookie_value(&keys, true).unwrap().unwrap();
        let next = RequestFlash::opened(&keys, Some(&sealed));

        assert_eq!(next.take_brought().as_deref(), Some("Saved."));
        assert_eq!(
            next.cookie_value(&keys, false).unwrap().as_deref(),
            Some("")
        );
    }

    #[test]
    fn a_failed_action_leaves_nothing_and_an_unshown_message_stays() {
        let keys = sofie_auth::SigningKeys::generate().unwrap();
        let failed = RequestFlash::default();
        *unpoisoned::lock(&failed.left()) = Some("Saved.".to_owned());
        let sealed = keys.seal_value(PURPOSE, b"Saved.").unwrap();
        let unshown = RequestFlash::opened(&keys, Some(&sealed));

        assert_eq!(failed.cookie_value(&keys, false).unwrap(), None);
        assert_eq!(unshown.cookie_value(&keys, false).unwrap(), None);
        assert!(
            RequestFlash::opened(&keys, Some("forged"))
                .take_brought()
                .is_none()
        );
    }
}
