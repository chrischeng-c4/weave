//! What the browser and the server say to each other, and the requests.

use std::pin::Pin;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use weave::Cancel;
use weave::http::{HttpError, Request};

/// Who is signed in. A real app has a login. Here a button chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Account {
    Ada,
    Ben,
}

impl Account {
    pub const ALL: [Self; 2] = [Self::Ada, Self::Ben];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Ada => "Ada",
            Self::Ben => "Ben",
        }
    }

    /// The token of the demo. It protects nothing: a real one comes from the
    /// login and is not in the code.
    #[must_use]
    pub fn token(self) -> &'static str {
        match self {
            Self::Ada => "demo-ada",
            Self::Ben => "demo-ben",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Open,
    Approved,
    Declined,
}

impl Status {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Approved => "approved",
            Self::Declined => "declined",
        }
    }
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub status: Status,
}

/// The selected item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub title: String,
    pub reason: String,
    pub notes: Vec<String>,
}

/// The input of a write. It has the account, so the request gets the login of
/// the user who clicked, also when another one signs in before it is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub account: Account,
    pub item: Item,
    pub status: Status,
}

/// A note for an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub account: Account,
    pub item: u32,
    pub text: String,
}

pub type Answer<T> = Result<T, HttpError>;
type Function<I, T> = Rc<dyn Fn(I, Cancel) -> Pin<Box<dyn Future<Output = Answer<T>>>>>;

/// The requests of a session. A native test gives functions of its own.
#[derive(Clone)]
pub struct Api {
    pub items: Function<Account, Vec<Item>>,
    pub detail: Function<(Account, u32), Detail>,
    pub decide: Function<Decision, Item>,
    pub note: Function<Note, ()>,
}

impl Api {
    /// The requests over HTTP.
    #[must_use]
    pub fn http() -> Self {
        Self {
            items: Rc::new(|account, cancel| Box::pin(items(account, cancel))),
            detail: Rc::new(|key, cancel| Box::pin(detail(key, cancel))),
            decide: Rc::new(|decision, cancel| Box::pin(decide(decision, cancel))),
            note: Rc::new(|written, cancel| Box::pin(note(written, cancel))),
        }
    }
}

fn signed(request: Request, account: Account) -> Request {
    request.header("authorization", &format!("Bearer {}", account.token()))
}

async fn items(account: Account, cancel: Cancel) -> Answer<Vec<Item>> {
    let request = signed(Request::get("/api/items"), account);
    request.send(&cancel).await?.json()
}

async fn detail((account, id): (Account, u32), cancel: Cancel) -> Answer<Detail> {
    let request = signed(Request::get(format!("/api/items/{id}")), account);
    request.send(&cancel).await?.json()
}

async fn decide(decision: Decision, cancel: Cancel) -> Answer<Item> {
    let path = format!("/api/items/{}/status", decision.item.id);
    let request = signed(Request::post(path), decision.account).json(&decision.status);
    request.send(&cancel).await?.json()
}

async fn note(note: Note, cancel: Cancel) -> Answer<()> {
    let path = format!("/api/items/{}/notes", note.item);
    let request = signed(Request::post(path), note.account).json(&note.text);
    request.send(&cancel).await.map(drop)
}
