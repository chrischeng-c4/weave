//! The time of one sign-in is a scope in a slot (ADR 0028, decision 58).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weave_async::testing::{Calls, TestClock, kept};
use weave_async::{Load, Write, load, write};
use weave_reactive::{ReadSignal, WriteSignal, effect, memo, scope, scope_slot, signal};

use crate::secs;

type Api = Calls<&'static str, Result<u32, &'static str>>;

/// The handles of one sign-in.
#[derive(Clone, Copy)]
struct Session {
    tasks: Load<&'static str, u32, &'static str>,
    save: Write<&'static str, u32, &'static str>,
}

/// The account changes in an effect, so memos that wait still find the old
/// signals. Then the view runs again before the effects inside it.
fn sessions(
    api: &Api,
    done: impl Fn() + Clone + 'static,
) -> (
    ReadSignal<Option<Session>>,
    WriteSignal<Option<&'static str>>,
) {
    let slot = scope_slot();
    let (account, set_account) = signal(None);
    let (session, set_session) = signal(None);
    let api = api.clone();
    effect(move || {
        let account = account.get();
        set_session.set(None);
        slot.clear();
        let Some(account) = account else { return };
        let done = done.clone();
        set_session.set(slot.enter(|| Session {
            tasks: load(move || Some(account), api.function()),
            save: write(api.function()).on_done(move |_, _| done()),
        }));
    });
    (session, set_account)
}

#[test]
fn a_slot_for_the_time_of_a_sign_in_ends_all_but_the_writes() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (session, set_account) = sessions(&api, || panic!("nobody is told"));
        let shown = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&shown);
        effect(move || {
            let value = session.get().map(|session| session.tasks.value().get());
            states.borrow_mut().push(value);
        });

        set_account.set(Some("anna"));
        clock.run_due();
        api.next().unwrap().answer(Ok(7));
        clock.run_due();
        let anna = session.get().unwrap();
        anna.save.run("write of anna");
        anna.tasks.reload();
        clock.run_due();
        let (written, reload) = (api.next().unwrap(), api.next().unwrap());

        set_account.set(Some("ben"));
        assert!(reload.cancel.is_cancelled());
        assert!(!written.cancel.is_cancelled(), "the write goes on");
        assert!(!anna.save.run("late"), "the old handle does nothing");
        written.answer(Ok(1));
        clock.run_due();
        assert_eq!(api.next().unwrap().input, "ben");
        assert!(api.next().is_none(), "the late answer starts nothing");

        set_account.set(None);
        clock.advance(secs(60));
        assert!(api.next().is_none());
        assert_eq!(
            *shown.borrow(),
            [None, Some(None), Some(Some(7)), Some(None), None]
        );
    });
    owner.dispose();
}

#[test]
fn the_write_of_the_old_account_ends_at_its_answer_and_frees_everything() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (session, set_account) = sessions(&api, || panic!("nobody is told"));
        set_account.set(Some("anna"));
        session.get().unwrap().save.run("write of anna");
        let written = api.next().unwrap();
        set_account.set(None);
        written.answer(Ok(1));
        clock.run_due();
    });
    owner.dispose();
    assert_eq!(kept(), 0);
}

/// An answer that says "signed out" ends the session from `on_done`, in the
/// batch of the driver, where the state of the write has just changed.
#[test]
fn a_sign_out_from_on_done_does_not_read_the_old_signals() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let sign_out = Rc::new(Cell::new(None::<WriteSignal<Option<&'static str>>>));
        let done = Rc::clone(&sign_out);
        let (session, set_account) = sessions(&api, move || done.get().unwrap().set(None));
        sign_out.set(Some(set_account));
        let shown = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&shown);
        effect(move || {
            let Some(Session { save, .. }) = session.get() else {
                states.borrow_mut().push("signed out");
                return;
            };
            // The view below the session: a memo and an effect.
            let busy = memo(move || save.running().get());
            let states = Rc::clone(&states);
            effect(move || {
                let both = busy.get() && save.running().get();
                states.borrow_mut().push(if both { "busy" } else { "idle" });
            });
        });
        set_account.set(Some("anna"));
        session.get().unwrap().save.run("a");
        api.next().unwrap().answer(Err("401"));
        clock.run_due();
        assert_eq!(
            *shown.borrow(),
            ["signed out", "idle", "busy", "signed out"]
        );
    });
    owner.dispose();
}
