//! The app with its API. The data is in memory and ends with the server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use weave::{App, Csp, Security};

use crate::api::{Account, Detail, Item, Status};

/// The items of each account, with what the page of an item shows.
type Items = HashMap<&'static str, Vec<(Item, Detail)>>;

#[derive(Clone)]
struct Store(Arc<Mutex<Items>>);

impl Store {
    /// Runs `f` with the item of this account.
    fn item<T>(
        &self,
        account: Account,
        id: u32,
        f: impl FnOnce(&mut (Item, Detail)) -> T,
    ) -> Result<T, StatusCode> {
        let mut items = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let own = items.entry(account.name()).or_default();
        let found = own.iter_mut().find(|(item, _)| item.id == id);
        found.map(f).ok_or(StatusCode::NOT_FOUND)
    }
}

impl Default for Store {
    fn default() -> Self {
        let item = |id, title: &str, reason: &str| {
            (
                Item {
                    id,
                    title: title.to_owned(),
                    status: Status::Open,
                },
                Detail {
                    title: title.to_owned(),
                    reason: reason.to_owned(),
                    notes: Vec::new(),
                },
            )
        };
        let ada = vec![
            item(1, "Laptop", "The old one does not start."),
            item(2, "Train tickets", "A visit to a customer."),
            item(3, "Desk lamp", "The room is dark."),
        ];
        let ben = vec![
            item(11, "Office plants", "The hall is empty."),
            item(12, "Headset", "For the calls."),
        ];
        let items = HashMap::from([(Account::Ada.name(), ada), (Account::Ben.name(), ben)]);
        Self(Arc::new(Mutex::new(items)))
    }
}

/// The account of the request, or 401.
struct SignedIn(Account);

impl<S: Sync> FromRequestParts<S> for SignedIn {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, StatusCode> {
        let login = parts.headers.get(header::AUTHORIZATION);
        let token = login
            .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let account = Account::ALL.into_iter().find(|one| one.token() == token);
        account.map(Self).ok_or(StatusCode::UNAUTHORIZED)
    }
}

async fn items(State(store): State<Store>, SignedIn(account): SignedIn) -> Json<Vec<Item>> {
    let items = store.0.lock().unwrap_or_else(PoisonError::into_inner);
    let own = items.get(account.name()).into_iter().flatten();
    Json(own.map(|(item, _)| item.clone()).collect())
}

async fn detail(
    State(store): State<Store>,
    SignedIn(account): SignedIn,
    Path(id): Path<u32>,
) -> Result<Json<Detail>, StatusCode> {
    store.item(account, id, |(_, detail)| Json(detail.clone()))
}

async fn decide(
    State(store): State<Store>,
    SignedIn(account): SignedIn,
    Path(id): Path<u32>,
    Json(status): Json<Status>,
) -> Result<Json<Item>, StatusCode> {
    store.item(account, id, |(item, _)| {
        item.status = status;
        Json(item.clone())
    })
}

async fn note(
    State(store): State<Store>,
    SignedIn(account): SignedIn,
    Path(id): Path<u32>,
    Json(text): Json<String>,
) -> Result<StatusCode, StatusCode> {
    if text.trim().is_empty() || text.chars().count() > 200 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    store.item(account, id, |(_, detail)| detail.notes.push(text))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The small backend of the app. `App::api` checks where a change comes from.
fn api() -> Router {
    Router::new()
        .route("/api/items", get(items))
        .route("/api/items/{id}", get(detail))
        .route("/api/items/{id}/status", post(decide))
        .route("/api/items/{id}/notes", post(note))
        .with_state(Store::default())
}

/// The app as `main.rs` serves it. The tests use it too.
pub fn server() -> App {
    crate::app()
        .security(Security::new().csp(Csp::new()))
        .public_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/public"))
        .api(api())
}
