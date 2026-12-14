//! Server functions for the `/console` showcase route.

use weave::{PageRequest, ServerFnError, server};

/// Returns the current list of console notes.
#[server]
pub async fn list_notes(req: PageRequest) -> Result<Vec<String>, ServerFnError> {
    use crate::store::ConsoleStore;
    Ok(req
        .state::<ConsoleStore>()
        .map(ConsoleStore::notes)
        .unwrap_or_default())
}

/// Appends a note to the in-memory console store and returns the updated list.
#[server]
pub async fn add_note(req: PageRequest, text: String) -> Result<Vec<String>, ServerFnError> {
    use crate::store::ConsoleStore;
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(ServerFnError::unprocessable("Note cannot be empty."));
    }
    let store = req
        .state::<ConsoleStore>()
        .ok_or_else(|| ServerFnError::new("console store is missing"))?;
    Ok(store.add_note(text))
}
