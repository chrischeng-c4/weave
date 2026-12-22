//! The logic of the example without a browser: `TestClock` moves the time, and
//! `Calls` answers the requests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use approvals::api::{Account, Answer, Api, Decision, Detail, Item, Note, Status};
use approvals::session::{NOTICE_TIME, Session, SignIn, sign_in};
use weave::http::HttpError;
use weave::testing::{Call, Calls, TestClock, kept};
use weave::{effect, memo, scope};

/// The test side of the API.
struct Server {
    items: Calls<Account, Answer<Vec<Item>>>,
    detail: Calls<(Account, u32), Answer<Detail>>,
    decide: Calls<Decision, Answer<Item>>,
    note: Calls<Note, Answer<()>>,
    /// Whether the pointer is on the notice.
    on_notice: Rc<Cell<bool>>,
}

fn item(id: u32, title: &str) -> Item {
    Item {
        id,
        title: title.to_owned(),
        status: Status::Open,
    }
}

fn detail(title: &str) -> Detail {
    Detail {
        title: title.to_owned(),
        reason: String::new(),
        notes: Vec::new(),
    }
}

fn status(status: u16) -> HttpError {
    HttpError::Status {
        status,
        body: String::new(),
        retry_after: None,
    }
}

/// Runs `test` in a scope that ends after it, and checks that nothing stays.
fn run(test: impl FnOnce(&TestClock, &Server, SignIn)) {
    let clock = TestClock::install();
    let before = kept();
    let server = Server {
        items: Calls::new(),
        detail: Calls::new(),
        decide: Calls::new(),
        note: Calls::new(),
        on_notice: Rc::default(),
    };
    let api = Api {
        items: Rc::new(server.items.function()),
        detail: Rc::new(server.detail.function()),
        decide: Rc::new(server.decide.function()),
        note: Rc::new(server.note.function()),
    };
    let on_notice = Rc::clone(&server.on_notice);
    let under: Rc<dyn Fn() -> bool> = Rc::new(move || on_notice.get());
    let ((), owner) = scope(|| test(&clock, &server, sign_in(api, under)));
    owner.dispose();
    assert_eq!(kept(), before, "nothing is left");
}

/// Signs in and answers the list.
fn session(clock: &TestClock, server: &Server, sign_in: SignIn, account: Account) -> Session {
    sign_in.enter(account);
    clock.run_due();
    let call = server.items.next().expect("the list loads");
    assert_eq!(call.input, account);
    call.answer(Ok(vec![item(1, "Laptop"), item(2, "Desk lamp")]));
    clock.run_due();
    current(sign_in)
}

fn current(sign_in: SignIn) -> Session {
    *sign_in.session().get().expect("signed in")
}

fn next<I: 'static, R: 'static>(clock: &TestClock, calls: &Calls<I, R>) -> Call<I, R> {
    clock.run_due();
    calls.next().expect("a request")
}

fn shown(session: Session) -> Vec<String> {
    let items = session.shown();
    items.into_iter().map(|item| item.title).collect()
}

#[test]
fn another_item_cancels_the_request_of_the_first() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.select(1);
        let first = next(clock, &server.detail);
        assert_eq!(first.input, (Account::Ada, 1));

        session.select(2);
        assert!(first.cancel.is_cancelled());
        let second = next(clock, &server.detail);
        first.answer(Ok(detail("Laptop")));
        clock.run_due();
        assert_eq!(session.detail().value().get(), None);

        second.answer(Ok(detail("Desk lamp")));
        clock.run_due();
        assert_eq!(session.detail().value().get(), Some(detail("Desk lamp")));
    });
}

#[test]
fn two_items_are_decided_at_a_time_and_each_one_once() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        session.decide(item(1, "Laptop"), Status::Declined);
        session.decide(item(2, "Desk lamp"), Status::Declined);
        assert_eq!(session.deciding(1), Some(Status::Approved));
        assert_eq!(session.deciding(2), Some(Status::Declined));

        let laptop = next(clock, &server.decide);
        let lamp = next(clock, &server.decide);
        assert_eq!(laptop.input.status, Status::Approved);
        assert_eq!(laptop.input.account, Account::Ada);
        assert!(server.decide.next().is_none(), "the second click sent none");

        lamp.answer(Ok(Item {
            status: Status::Declined,
            ..item(2, "Desk lamp")
        }));
        clock.run_due();
        assert_eq!(session.deciding(2), None);
        assert_eq!(session.deciding(1), Some(Status::Approved));
        let states: Vec<_> = session.shown().iter().map(|item| item.status).collect();
        assert_eq!(states, [Status::Open, Status::Declined]);
        assert_eq!(
            session.notice().get().as_deref(),
            Some("\"Desk lamp\" is declined.")
        );
        assert!(server.items.next().is_none(), "a good answer needs no load");
        laptop.answer(Ok(item(1, "Laptop")));
        clock.run_due();
    });
}

#[test]
fn a_failed_decision_names_its_item_also_when_the_filter_hides_it() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        session.filter("LAMP");
        assert_eq!(shown(session), ["Desk lamp"]);

        next(clock, &server.decide).answer(Err(status(409)));
        clock.run_due();
        let notice = session.notice().get().unwrap();
        assert!(notice.contains("\"Laptop\" was not changed"), "{notice}");
        assert_eq!(server.items.next().unwrap().input, Account::Ada, "it loads");
    });
}

#[test]
fn after_the_time_limit_the_notice_does_not_say_that_nothing_happened() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        let _call = next(clock, &server.decide);
        clock.advance(Duration::from_secs(60));
        let notice = session.notice().get().unwrap();
        assert_eq!(
            notice,
            "There is no answer for \"Laptop\". Check its state."
        );
        assert!(server.items.next().is_some(), "it loads");
    });
}

#[test]
fn a_notice_waits_while_the_pointer_is_on_it() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        let say = |text: &str| {
            session.decide(item(1, text), Status::Approved);
            next(clock, &server.decide).answer(Ok(item(1, text)));
            clock.run_due();
        };
        let second = Duration::from_secs(1);
        say("Laptop");
        clock.advance(NOTICE_TIME - second);
        session.hold_notice("mouse");
        clock.advance(NOTICE_TIME * 2);
        assert!(session.notice().get().is_some(), "it waits");
        session.release_notice();
        clock.advance(second);
        assert_eq!(session.notice().get(), None);

        say("Laptop");
        clock.advance(NOTICE_TIME - second);
        say("Laptop");
        clock.advance(NOTICE_TIME - second);
        assert!(
            session.notice().get().is_some(),
            "each one has its own time"
        );
        clock.advance(second);
        assert_eq!(session.notice().get(), None);
    });
}

#[test]
fn a_second_result_does_not_end_the_wait_under_the_pointer() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        session.decide(item(2, "Desk lamp"), Status::Approved);
        let laptop = next(clock, &server.decide);
        let lamp = next(clock, &server.decide);
        laptop.answer(Ok(item(1, "Laptop")));
        clock.run_due();
        session.hold_notice("mouse");
        lamp.answer(Ok(item(2, "Desk lamp")));
        clock.run_due();
        clock.advance(NOTICE_TIME);
        clock.advance(NOTICE_TIME);
        assert!(session.notice().get().is_some(), "it waits");

        // The new text has the whole time once the pointer left.
        session.release_notice();
        clock.advance(NOTICE_TIME - Duration::from_secs(1));
        assert!(session.notice().get().is_some());
        clock.advance(Duration::from_secs(1));
        assert_eq!(session.notice().get(), None);
    });
}

#[test]
fn a_notice_under_a_still_pointer_stays_without_a_pointer_event() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        server.on_notice.set(true);
        next(clock, &server.decide).answer(Ok(item(1, "Laptop")));
        clock.run_due();
        for _ in 0..3 {
            clock.advance(NOTICE_TIME);
            assert!(session.notice().get().is_some(), "the pointer is on it");
        }
        server.on_notice.set(false);
        clock.advance(NOTICE_TIME);
        assert_eq!(session.notice().get(), None);
    });
}

/// Decides the laptop, so that the notice says it.
fn approve(clock: &TestClock, server: &Server, session: Session) {
    session.decide(item(1, "Laptop"), Status::Approved);
    next(clock, &server.decide).answer(Ok(item(1, "Laptop")));
    clock.run_due();
}

#[test]
fn a_touch_on_the_notice_does_not_hold_it() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        approve(clock, server, session);
        session.hold_notice("touch");
        // A touch screen keeps `:hover` after a tap.
        server.on_notice.set(true);
        clock.advance(NOTICE_TIME);
        assert_eq!(session.notice().get(), None);
    });
}

#[test]
fn a_pen_holds_the_notice() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        approve(clock, server, session);
        session.hold_notice("pen");
        clock.advance(NOTICE_TIME * 2);
        assert!(session.notice().get().is_some(), "it waits");
        session.release_notice();
        clock.advance(NOTICE_TIME);
        assert_eq!(session.notice().get(), None);
    });
}

#[test]
fn a_notice_under_the_hover_of_a_tap_goes_away_and_a_mouse_holds_it_again() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        server.on_notice.set(true);
        session.pointer("touch");
        approve(clock, server, session);
        clock.advance(NOTICE_TIME);
        assert_eq!(session.notice().get(), None);

        session.pointer("mouse");
        approve(clock, server, session);
        clock.advance(NOTICE_TIME);
        assert!(session.notice().get().is_some(), "the mouse is on it");
        server.on_notice.set(false);
        clock.advance(NOTICE_TIME);
    });
}

#[test]
fn the_dialog_says_what_its_check_of_the_item_found() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.select(1);
        next(clock, &server.detail).answer(Ok(detail("Laptop")));
        clock.run_due();
        session.open_note(1);
        let dialog = *session.dialog().get().unwrap();
        dialog.write("why?");
        dialog.save();
        next(clock, &server.note).answer(Err(status(502)));
        clock.run_due();
        assert_eq!(dialog.check_state(), None, "not asked yet");
        let says = |text: &str| assert_eq!(dialog.check_state().as_deref(), Some(text));

        dialog.check();
        says("Loading…");
        next(clock, &server.detail).answer(Ok(detail("Laptop")));
        clock.run_due();
        says("Loaded. No notes.");

        dialog.check();
        next(clock, &server.detail).answer(Ok(Detail {
            notes: vec!["why?".to_owned()],
            ..detail("Laptop")
        }));
        clock.run_due();
        says("Loaded. Notes: why?");

        dialog.check();
        next(clock, &server.detail).answer(Err(status(502)));
        clock.run_due();
        says("The item did not load. Try again.");

        // The next save starts anew: its result has not been checked.
        dialog.save();
        assert_eq!(dialog.check_state(), None);
        next(clock, &server.note).answer(Err(status(502)));
        clock.run_due();
        assert_eq!(dialog.check_state(), None);
    });
}

/// A decision of the laptop that the server answers with `error`.
fn notice_after(error: HttpError) -> String {
    let mut seen = String::new();
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.decide(item(1, "Laptop"), Status::Approved);
        next(clock, &server.decide).answer(Err(error));
        clock.run_due();
        seen = session.notice().get().unwrap();
    });
    seen
}

#[test]
fn only_a_refused_write_says_that_nothing_changed() {
    for error in [
        status(400),
        status(403),
        status(404),
        status(409),
        status(422),
    ] {
        let notice = notice_after(error);
        assert!(notice.contains("\"Laptop\" was not changed"), "{notice}");
    }
    for error in [
        HttpError::Decode("no JSON".to_owned()),
        HttpError::Network("lost".to_owned()),
        status(408),
        status(500),
        status(502),
        status(504),
    ] {
        let notice = notice_after(error);
        assert_eq!(
            notice,
            "There is no answer for \"Laptop\". Check its state."
        );
    }
}

#[test]
fn only_a_refused_note_says_that_it_was_not_saved() {
    for (error, refused) in [
        (status(409), true),
        (status(422), true),
        (status(408), false),
        (status(502), false),
        (HttpError::Network("lost".to_owned()), false),
    ] {
        run(|clock, server, sign_in| {
            let session = session(clock, server, sign_in, Account::Ada);
            session.open_note(1);
            let dialog = *session.dialog().get().unwrap();
            dialog.write("why?");
            dialog.save();
            next(clock, &server.note).answer(Err(error));
            clock.run_due();
            let problem = dialog.problem().unwrap();
            assert_eq!(problem == "The note was not saved.", refused, "{problem}");
            assert_eq!(dialog.unsure(), !refused, "{problem}");
        });
    }
}

#[test]
fn a_note_closes_its_dialog_and_a_failed_one_keeps_it() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.select(1);
        next(clock, &server.detail).answer(Ok(detail("Laptop")));
        clock.run_due();

        session.open_note(1);
        let dialog = *session.dialog().get().unwrap();
        dialog.save();
        clock.run_due();
        assert!(server.note.next().is_none(), "an empty note is not sent");
        dialog.write("why?");
        dialog.save();
        dialog.save();
        next(clock, &server.note).answer(Err(status(500)));
        clock.run_due();
        assert!(server.note.next().is_none(), "one request");
        assert!(session.dialog().get().is_some());
        assert!(dialog.problem().is_some());
        assert_eq!(dialog.text().get(), "why?");

        dialog.save();
        let call = next(clock, &server.note);
        assert_eq!((call.input.item, &*call.input.text), (1, "why?"));
        call.answer(Ok(()));
        clock.run_due();
        assert!(session.dialog().get().is_none());
        assert_eq!(
            session.notice().get().as_deref(),
            Some("The note is saved.")
        );
        assert_eq!(server.detail.next().unwrap().input, (Account::Ada, 1));
    });
}

#[test]
fn a_closed_dialog_does_not_stop_its_note() {
    run(|clock, server, sign_in| {
        let session = session(clock, server, sign_in, Account::Ada);
        session.open_note(1);
        let dialog = *session.dialog().get().unwrap();
        dialog.write("why?");
        dialog.save();
        let call = next(clock, &server.note);
        session.close_note();
        assert!(session.dialog().get().is_none());
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(()));
        clock.run_due();
        assert_eq!(session.notice().get(), None, "nobody is told");
    });
}

#[test]
fn the_next_account_sees_nothing_of_the_first() {
    for sign_out in [false, true] {
        run(|clock, server, sign_in| {
            let ada = session(clock, server, sign_in, Account::Ada);
            ada.select(1);
            let load = next(clock, &server.detail);
            ada.decide(item(1, "Laptop"), Status::Approved);
            let write = next(clock, &server.decide);

            if sign_out {
                sign_in.leave();
                assert!(sign_in.session().get().is_none());
            }
            let ben = session(clock, server, sign_in, Account::Ben);
            assert!(load.cancel.is_cancelled());
            assert!(!write.cancel.is_cancelled(), "the write goes on");
            assert_eq!(write.input.account, Account::Ada);
            load.answer(Ok(detail("Laptop")));
            write.answer(Err(status(401)));
            clock.run_due();
            assert_eq!(ben.notice().get(), None);
            assert_eq!(ben.detail().value().get(), None);
            assert_eq!(sign_in.account().get(), Some(Account::Ben));
            assert!(server.decide.next().is_none());
        });
    }
}

#[test]
fn a_refused_login_ends_the_session_from_on_done() {
    run(|clock, server, sign_in| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        // The view: a memo and an effect that read the old write.
        effect(move || {
            let Some(session) = sign_in.session().get() else {
                states.borrow_mut().push("signed out");
                return;
            };
            let busy = memo(move || session.deciding(1).is_some());
            let states = Rc::clone(&states);
            effect(move || {
                let both = busy.get() && session.deciding(1).is_some();
                states.borrow_mut().push(if both { "busy" } else { "idle" });
            });
        });
        let session = session(clock, server, sign_in, Account::Ada);
        assert!(!sign_in.was_refused().get());
        session.decide(item(1, "Laptop"), Status::Approved);
        next(clock, &server.decide).answer(Err(status(401)));
        clock.run_due();
        assert_eq!(*seen.borrow(), ["signed out", "idle", "busy", "signed out"]);
        assert!(sign_in.was_refused().get());

        sign_in.enter(Account::Ben);
        assert!(!sign_in.was_refused().get());
    });
}

#[test]
fn a_refused_login_of_a_load_or_a_note_ends_the_session_too() {
    run(|clock, server, sign_in| {
        sign_in.enter(Account::Ada);
        next(clock, &server.items).answer(Err(status(401)));
        clock.run_due();
        assert!(sign_in.session().get().is_none());

        let first = session(clock, server, sign_in, Account::Ada);
        first.select(1);
        next(clock, &server.detail).answer(Err(status(401)));
        clock.run_due();
        assert!(sign_in.session().get().is_none());

        let second = session(clock, server, sign_in, Account::Ada);
        second.open_note(1);
        let dialog = *second.dialog().get().unwrap();
        dialog.write("why?");
        dialog.save();
        next(clock, &server.note).answer(Err(status(401)));
        clock.run_due();
        assert!(sign_in.session().get().is_none());
        assert!(sign_in.was_refused().get());
    });
}
