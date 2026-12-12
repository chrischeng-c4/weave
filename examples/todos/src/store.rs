//! The list of items. It lives in the memory of the server: a restart empties it.

use std::sync::{Arc, Mutex};

/// The state of the app. Cloning it shares the list.
#[derive(Clone, Default)]
pub struct Todos(Arc<Mutex<Vec<String>>>);

impl Todos {
    pub fn add(&self, item: String) {
        self.0.lock().expect("the list is not poisoned").push(item);
    }

    pub fn all(&self) -> Vec<String> {
        self.0.lock().expect("the list is not poisoned").clone()
    }
}
