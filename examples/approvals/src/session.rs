//! What the page does, apart from its HTML. A native test runs it with a
//! `TestClock` and functions of its own in place of the API.

use std::cell::Cell;
use std::ops::Deref;
use std::rc::Rc;
use std::time::Duration;

use weave::http::HttpError;
use weave::{
    Failure, Load, ReadSignal, Timer, Write, WriteEach, WriteSignal, effect, load, scope_slot,
    signal, timeout, write, write_each,
};

use crate::api::{Account, Api, Decision, Detail, Item, Note, Status};

/// How long a notice stays.
pub const NOTICE_TIME: Duration = Duration::from_secs(6);

/// The handles of one session or one dialog, with a number of their own. The
/// view builds its part again when the number changes.
#[derive(Clone, Copy)]
pub struct Part<T> {
    pub number: u32,
    handles: T,
}

impl<T> PartialEq for Part<T> {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

impl<T> Deref for Part<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.handles
    }
}

/// Makes the handles for each value of `key`, in a slot. `None` ends them.
///
/// The change is in an effect, and a handler only writes `key`. So `on_done`
/// can end its own session: a memo that waits still finds the old signals.
fn in_slot<K: Clone + 'static, T: Copy + 'static>(
    key: ReadSignal<Option<K>>,
    make: impl Fn(K) -> T + 'static,
) -> ReadSignal<Option<Part<T>>> {
    let slot = scope_slot();
    let (part, set_part) = signal(None);
    let count = Cell::new(0);
    effect(move || {
        let key = key.get();
        set_part.set(None);
        slot.clear();
        let Some(key) = key else { return };
        count.set(count.get() + 1);
        let number = count.get();
        set_part.set(slot.enter(|| Part {
            number,
            handles: make(key),
        }));
    });
    part
}

/// Who is signed in, and the session of that account.
#[derive(Clone, Copy)]
pub struct SignIn {
    login: Login,
    account: ReadSignal<Option<Account>>,
    refused: ReadSignal<bool>,
    session: ReadSignal<Option<Part<Session>>>,
}

/// The part of the sign-in that a session can end.
#[derive(Clone, Copy)]
struct Login {
    set_account: WriteSignal<Option<Account>>,
    set_refused: WriteSignal<bool>,
}

impl Login {
    /// Ends the session when the server does not know the login any more.
    fn check(self, failure: &Failure<HttpError>) {
        if matches!(
            failure,
            Failure::Failed(HttpError::Status { status: 401, .. })
        ) {
            self.set_refused.set(true);
            self.set_account.set(None);
        }
    }
}

/// `on_notice` says whether the pointer is on the notice now.
pub fn sign_in(api: Api, on_notice: Rc<dyn Fn() -> bool>) -> SignIn {
    let (account, set_account) = signal(None);
    let (refused, set_refused) = signal(false);
    let login = Login {
        set_account,
        set_refused,
    };
    let session = in_slot(account, move |account| {
        Session::new(account, &api, login, Rc::clone(&on_notice))
    });
    SignIn {
        login,
        account,
        refused,
        session,
    }
}

impl SignIn {
    pub fn enter(self, account: Account) {
        self.login.set_refused.set(false);
        self.login.set_account.set(Some(account));
    }

    pub fn leave(self) {
        self.login.set_account.set(None);
    }

    pub fn account(self) -> ReadSignal<Option<Account>> {
        self.account
    }

    /// Whether the server ended the last session.
    pub fn was_refused(self) -> ReadSignal<bool> {
        self.refused
    }

    pub fn session(self) -> ReadSignal<Option<Part<Session>>> {
        self.session
    }
}

/// The line about the notes of an item.
#[must_use]
pub fn notes(detail: &Detail) -> String {
    match &*detail.notes {
        [] => "No notes.".to_owned(),
        notes => format!("Notes: {}", notes.join("; ")),
    }
}

/// The answer that says that the server did not do a write: a status from 400
/// to 499, but not 408. After anything else it may have done it, also after an
/// answer that it cannot read: such an answer had a good status.
fn refusal(failure: &Failure<HttpError>) -> Option<&HttpError> {
    match failure {
        Failure::Failed(error @ HttpError::Status { status, .. })
            if (400..500).contains(status) && *status != 408 =>
        {
            Some(error)
        }
        _ => None,
    }
}

/// A line above the list that goes away.
#[derive(Clone, Copy)]
struct Notice {
    text: ReadSignal<Option<String>>,
    set_text: WriteSignal<Option<String>>,
    hide: Timer,
    /// Between `pointerenter` and `pointerleave`.
    held: ReadSignal<bool>,
    set_held: WriteSignal<bool>,
    /// Whether the last pointer was a touch, for the function of the timer.
    set_touch: WriteSignal<bool>,
}

impl Notice {
    fn new(on_notice: Rc<dyn Fn() -> bool>) -> Self {
        let (text, set_text) = signal(None);
        let (held, set_held) = signal(false);
        let (touch, set_touch) = signal(false);
        // It runs one time without a notice, which changes nothing. `cancel`
        // would end it for good.
        let hide = timeout(NOTICE_TIME, move |hide| {
            // A notice that appears under a pointer that does not move can
            // get no `pointerenter`, so this looks too.
            // A touch screen keeps `:hover` after a tap, so a touch does not
            // count.
            if text.with(Option::is_some) && !touch.get() && on_notice() {
                hide.restart();
            } else {
                set_text.set(None);
            }
        });
        Self {
            text,
            set_text,
            hide,
            held,
            set_held,
            set_touch,
        }
    }

    fn say(self, text: String) {
        self.set_text.set(Some(text));
        self.hide.restart();
        // `restart` ends a pause, but the pointer is still there.
        if self.held.get() {
            self.hide.pause();
        }
    }

    fn pointer(self, kind: &str) {
        self.set_touch.set(kind == "touch");
    }

    /// A mouse or a pen can stay on the notice. A finger cannot, and it would
    /// leave the notice paused.
    fn hold(self, kind: &str) {
        self.pointer(kind);
        if matches!(kind, "mouse" | "pen") {
            self.set_held.set(true);
            self.hide.pause();
        }
    }

    fn release(self) {
        self.set_held.set(false);
        self.hide.resume();
    }
}

/// The loads, the writes and the state of one sign-in.
#[derive(Clone, Copy)]
pub struct Session {
    account: Account,
    items: Load<Account, Vec<Item>, HttpError>,
    filter: ReadSignal<String>,
    set_filter: WriteSignal<String>,
    selected: ReadSignal<Option<u32>>,
    select: WriteSignal<Option<u32>>,
    detail: Load<(Account, u32), Detail, HttpError>,
    decide: WriteEach<u32, Decision, Item, HttpError>,
    set_noted: WriteSignal<Option<u32>>,
    dialog: ReadSignal<Option<Part<Dialog>>>,
    notice: Notice,
}

impl Session {
    fn new(account: Account, api: &Api, login: Login, on_notice: Rc<dyn Fn() -> bool>) -> Self {
        let notice = Notice::new(on_notice);
        let (filter, set_filter) = signal(String::new());
        let get_items = api.items.clone();
        let items = load(
            move || Some(account),
            move |account, cancel| get_items(account, cancel),
        );

        // Another item cancels the request of the last one.
        let (selected, select) = signal(None);
        let get_detail = api.detail.clone();
        let detail = load(
            move || selected.get().map(|id| (account, id)),
            move |key, cancel| get_detail(key, cancel),
        );
        effect(move || {
            let errors = [items.error().get(), detail.error().get()];
            for error in errors.iter().flatten() {
                login.check(error);
            }
        });

        // Here and not in the item: a filter can take the item away.
        let send = api.decide.clone();
        let decide = write_each(
            |decision: &Decision| decision.item.id,
            move |decision, cancel| send(decision, cancel),
        )
        .on_done(move |decision, result| {
            let title = &decision.item.title;
            match result {
                Ok(item) => {
                    items.edit(|all| {
                        for old in all.iter_mut().filter(|old| old.id == item.id) {
                            old.clone_from(item);
                        }
                    });
                    notice.say(format!("\"{title}\" is {}.", decision.status.label()));
                }
                Err(failure) => {
                    login.check(failure);
                    notice.say(match refusal(failure) {
                        Some(error) => format!("\"{title}\" was not changed: {error}."),
                        None => format!("There is no answer for \"{title}\". Check its state."),
                    });
                    items.reload();
                }
            }
        });

        let (noted, set_noted) = signal(None);
        let send = api.note.clone();
        let dialog = in_slot(noted, move |item| {
            let (asked, set_asked) = signal(false);
            let send = send.clone();
            let save =
                write(move |note, cancel| send(note, cancel)).on_done(
                    move |_, result| match result {
                        Ok(()) => {
                            set_noted.set(None);
                            notice.say("The note is saved.".to_owned());
                            detail.reload();
                        }
                        Err(failure) => login.check(failure),
                    },
                );
            let (text, set_text) = signal(String::new());
            Dialog {
                account,
                item,
                text,
                set_text,
                save,
                detail,
                asked,
                set_asked,
            }
        });

        Self {
            account,
            items,
            filter,
            set_filter,
            selected,
            select,
            detail,
            decide,
            set_noted,
            dialog,
            notice,
        }
    }

    pub fn account(self) -> Account {
        self.account
    }

    pub fn items(self) -> Load<Account, Vec<Item>, HttpError> {
        self.items
    }

    /// The items that the filter leaves.
    pub fn shown(self) -> Vec<Item> {
        let filter = self.filter.get().to_lowercase();
        let mut items = self.items.value().get().unwrap_or_default();
        items.retain(|item| item.title.to_lowercase().contains(&filter));
        items
    }

    pub fn filter(self, text: &str) {
        self.set_filter.set(text.to_owned());
    }

    pub fn selected(self) -> ReadSignal<Option<u32>> {
        self.selected
    }

    pub fn select(self, id: u32) {
        self.select.set(Some(id));
    }

    pub fn detail(self) -> Load<(Account, u32), Detail, HttpError> {
        self.detail
    }

    pub fn decide(self, item: Item, status: Status) {
        self.decide.run(Decision {
            account: self.account,
            item,
            status,
        });
    }

    /// The decision that is on its way for this item.
    pub fn deciding(self, id: u32) -> Option<Status> {
        self.decide.running(&id).map(|decision| decision.status)
    }

    pub fn open_note(self, id: u32) {
        self.set_noted.set(Some(id));
    }

    /// A note that was sent goes on, and nobody hears of its end.
    pub fn close_note(self) {
        self.set_noted.set(None);
    }

    pub fn dialog(self) -> ReadSignal<Option<Part<Dialog>>> {
        self.dialog
    }

    pub fn notice(self) -> ReadSignal<Option<String>> {
        self.notice.text
    }

    /// A pointer of this `pointerType` went down.
    pub fn pointer(self, kind: &str) {
        self.notice.pointer(kind);
    }

    /// A pointer of this `pointerType` came onto the notice.
    pub fn hold_notice(self, kind: &str) {
        self.notice.hold(kind);
    }

    pub fn release_notice(self) {
        self.notice.release();
    }
}

/// The dialog for a note. Its scope ends when it closes.
#[derive(Clone, Copy)]
pub struct Dialog {
    account: Account,
    item: u32,
    text: ReadSignal<String>,
    set_text: WriteSignal<String>,
    save: Write<Note, (), HttpError>,
    detail: Load<(Account, u32), Detail, HttpError>,
    /// Whether the user asked for the item again, after the last save.
    asked: ReadSignal<bool>,
    set_asked: WriteSignal<bool>,
}

impl Dialog {
    pub fn text(self) -> ReadSignal<String> {
        self.text
    }

    pub fn write(self, text: &str) {
        self.set_text.set(text.to_owned());
    }

    pub fn save(self) {
        let text = self.text.get().trim().to_owned();
        if !text.is_empty() {
            self.set_asked.set(false);
            self.save.run(Note {
                account: self.account,
                item: self.item,
                text,
            });
        }
    }

    pub fn saving(self) -> ReadSignal<bool> {
        self.save.running()
    }

    pub fn problem(self) -> Option<&'static str> {
        self.save
            .error()
            .get()
            .map(|failure| match refusal(&failure) {
                Some(_) => "The note was not saved.",
                None => "There is no answer. The note may be saved: check before you try again.",
            })
    }

    /// Loads the item again, to see whether the note is there.
    pub fn check(self) {
        self.set_asked.set(true);
        self.detail.reload();
    }

    /// What the load of [`Dialog::check`] says.
    pub fn check_state(self) -> Option<String> {
        if !self.asked.get() {
            return None;
        }
        if self.detail.running().get() {
            return Some("Loading…".to_owned());
        }
        if self.detail.error().get().is_some() {
            return Some("The item did not load. Try again.".to_owned());
        }
        let value = self.detail.value();
        value.with(|detail| Some(format!("Loaded. {}", notes(detail.as_ref()?))))
    }

    /// Whether the last save failed and the server may have done it.
    pub fn unsure(self) -> bool {
        let error = self.save.error().get();
        error.is_some_and(|failure| refusal(&failure).is_none())
    }
}
