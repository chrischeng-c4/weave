//! Server functions for the todos example.
//!
//! Compiled under both `ssr` (exposed as `POST /_weave/fn/<name>`) and
//! `hydrate` (`wasm32`, calling the server via `fetch`).

use weave::{PageRequest, ServerFnError, server};

/// Returns the current list of todo items.
#[server]
pub async fn list_todos(req: PageRequest) -> Result<Vec<String>, ServerFnError> {
    use crate::store::Todos;
    Ok(req.state::<Todos>().map(Todos::all).unwrap_or_default())
}

/// Validates and appends a todo item, returning the updated list.
#[server]
pub async fn add_todo(req: PageRequest, item: String) -> Result<Vec<String>, ServerFnError> {
    use crate::store::Todos;
    let item = item.trim().to_owned();
    if item.is_empty() {
        return Err(ServerFnError::unprocessable("Type an item first."));
    }
    if item.chars().count() > 100 {
        return Err(ServerFnError::unprocessable("The item is too long."));
    }
    let todos = req
        .state::<Todos>()
        .ok_or_else(|| ServerFnError::new("todo store is missing"))?;
    todos.add(item);
    Ok(todos.all())
}
