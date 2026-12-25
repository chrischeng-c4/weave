//! The data of the example. It is in memory and ends with the server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// One note for each user. Keep the data of one user apart from the others.
#[derive(Clone, Default)]
pub struct Notes(Arc<Mutex<HashMap<String, String>>>);

impl Notes {
    #[must_use]
    pub fn get(&self, user: &str) -> String {
        let notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notes.get(user).cloned().unwrap_or_default()
    }

    pub fn set(&self, user: &str, note: &str) {
        let mut notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notes.insert(user.to_owned(), note.to_owned());
    }
}
