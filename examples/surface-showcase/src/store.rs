//! In-memory store for the `/console` showcase route.

use std::sync::{Arc, Mutex};

/// Thread-safe note store shared across requests and `#[server]` functions.
#[derive(Clone)]
pub struct ConsoleStore {
    notes: Arc<Mutex<Vec<String>>>,
}

impl Default for ConsoleStore {
    fn default() -> Self {
        Self {
            notes: Arc::new(Mutex::new(vec![
                "critical: Check API latency".to_owned(),
                "info: Surface CSS hashed & cached".to_owned(),
            ])),
        }
    }
}

impl ConsoleStore {
    pub fn notes(&self) -> Vec<String> {
        self.notes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn add_note(&self, note: String) -> Vec<String> {
        let mut guard = self
            .notes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.push(note);
        guard.clone()
    }
}
