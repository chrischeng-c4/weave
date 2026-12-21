//! A sketch of the design in ADR 0028, not an API.
//!
//! It shows that the design works on the public functions of `weave-reactive`
//! as they are, and what the semantics are in the cases that are easy to get
//! wrong. The first implementation issue replaces it.

mod calls;
mod driver;
mod request;
mod scope_slot;
mod timer;

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use weave_reactive::{effect, scope, signal};

use calls::Calls;
use driver::TestClock;
use request::{Failure, load, write};
use scope_slot::scope_slot;
use timer::timeout;

type Api = Calls<&'static str, Result<u32, &'static str>>;

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn log() -> (Rc<RefCell<Vec<u32>>>, impl Fn(u32) + Clone) {
    let seen = Rc::<RefCell<Vec<u32>>>::default();
    let into = Rc::clone(&seen);
    (seen, move |entry| into.borrow_mut().push(entry))
}

#[test]
fn a_reload_and_a_failed_reload_keep_the_old_value() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        let state = || {
            (
                tasks.value().get(),
                tasks.error().get(),
                tasks.running().get(),
            )
        };
        assert_eq!(state(), (None, None, true));
        assert!(api.next().is_none(), "no request while the island is built");
        clock.run_due();
        api.next().unwrap().answer(Ok(1));
        clock.run_due();
        assert_eq!(state(), (Some(1), None, false));

        tasks.reload();
        clock.run_due();
        assert_eq!(state(), (Some(1), None, true), "old value, reload runs");
        api.next().unwrap().answer(Err("offline"));
        clock.run_due();
        let failed = Some(Failure::Failed("offline"));
        assert_eq!(state(), (Some(1), failed.clone(), false), "reload failed");

        tasks.reload();
        clock.run_due();
        assert_eq!(state(), (Some(1), failed, true), "the error stays too");
        api.next().unwrap().answer(Ok(2));
        clock.run_due();
        assert_eq!(state(), (Some(2), None, false));
    });
    owner.dispose();
}

#[test]
fn another_key_cancels_the_request_and_forgets_the_value() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function());
        clock.run_due();
        let first = api.next().unwrap();
        select.set(Some("b"));
        assert!(first.cancel.is_cancelled());
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(messages.value().get(), None, "a late answer is dropped");
        let second = api.next().unwrap();
        assert_eq!(second.input, "b");
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!(messages.value().get(), Some(2));

        select.set(Some("b"));
        clock.run_due();
        assert!(api.next().is_none(), "the same key is no trigger");
        select.set(None);
        clock.run_due();
        assert_eq!(messages.value().get(), None);
        assert!(!messages.running().get());
        assert!(api.next().is_none());
    });
    owner.dispose();
}

#[test]
fn triggers_during_a_request_give_one_more_and_its_answer_is_used() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        let first = api.next().unwrap();
        for _ in 0..5 {
            tasks.reload();
        }
        clock.run_due();
        assert!(api.next().is_none(), "one request at a time");
        assert!(!first.cancel.is_cancelled());
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(1), "the answer is not wasted");
        assert!(tasks.running().get());
        api.next().unwrap().answer(Ok(2));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(2));
        assert!(api.next().is_none(), "five triggers, one request");
    });
    owner.dispose();
}

#[test]
fn a_reload_gathers_triggers_and_a_steady_flow_does_not_hold_it() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function()).gather(secs(2));
        clock.run_due();
        api.next().unwrap().answer(Ok(0));
        clock.run_due();
        tasks.reload();
        clock.advance(secs(1));
        tasks.reload();
        assert!(api.next().is_none());
        clock.advance(secs(1));
        api.next().expect("two seconds after the first trigger");
    });
    owner.dispose();
}

#[test]
fn a_time_limit_cancels_the_call_and_the_next_trigger_works() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function()).time_limit(secs(10));
        clock.run_due();
        let call = api.next().unwrap();
        let (aborted, abort) = log();
        call.cancel.on_cancel(move || abort(1));
        clock.advance(secs(10));
        assert_eq!(*aborted.borrow(), [1]);
        assert_eq!(tasks.error().get(), Some(Failure::TimedOut));
        assert!(!tasks.running().get());
        clock.advance(secs(600));
        assert!(api.next().is_none(), "no retry by itself");
        tasks.reload();
        clock.run_due();
        api.next().unwrap().answer(Ok(1));
        clock.advance(secs(10));
        assert_eq!(tasks.value().get(), Some(1), "the answer comes first");
        assert_eq!(tasks.error().get(), None);
    });
    owner.dispose();
}

#[test]
fn an_edit_wins_over_a_request_that_started_before_it() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        api.next().unwrap().answer(Ok(1));
        clock.run_due();
        tasks.edit(|value| *value = 5);
        clock.run_due();
        assert!(api.next().is_none(), "an edit alone is no trigger");
        tasks.reload();
        clock.run_due();
        let old = api.next().unwrap();
        tasks.edit(|value| *value = 6);
        assert!(old.cancel.is_cancelled());
        old.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(6));
        api.next().unwrap().answer(Ok(7));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(7));
    });
    owner.dispose();
}

#[test]
fn without_a_clock_nothing_runs_and_the_state_is_the_first_one_of_the_browser() {
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        let nothing = load(|| None, api.function());
        tasks.reload();
        timeout(Duration::ZERO, || panic!("no timer on the server"));
        assert!(!write(api.function()).run("save"));
        assert_eq!((tasks.value().get(), tasks.running().get()), (None, true));
        assert!(!nothing.running().get());
        assert!(api.next().is_none());
    });
    owner.dispose();
}

#[test]
fn a_slot_ends_the_requests_and_timers_of_the_dialog_before() {
    let clock = TestClock::install();
    let api = Api::new();
    let (seen, note) = log();
    let (dialog, owner) = scope(scope_slot);
    // From here on as in an event handler: no scope runs.
    let open = |key, mark| {
        let note = note.clone();
        dialog.enter(|| {
            timeout(secs(1), move || note(mark));
            load(move || Some(key), api.function())
        })
    };
    let first = open("a", 1).unwrap();
    clock.run_due();
    let call = api.next().unwrap();
    open("b", 2).unwrap();
    assert!(call.cancel.is_cancelled());
    first.reload();
    clock.advance(secs(1));
    assert_eq!(
        api.next().unwrap().input,
        "b",
        "`first` is gone, without a panic"
    );
    assert_eq!(*seen.borrow(), [2]);
    owner.dispose();
    assert!(open("c", 3).is_none(), "the island is gone");
    clock.advance(secs(5));
    assert_eq!(*seen.borrow(), [2]);
}

#[test]
fn a_slot_that_is_entered_again_from_inside_keeps_one_scope() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let (slot, owner) = scope(scope_slot);
    slot.enter(|| {
        let inner = note.clone();
        slot.enter(|| timeout(secs(1), move || inner(1)));
        let outer = note.clone();
        timeout(secs(1), move || outer(2));
    });
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [2]);
    owner.dispose();
}

#[test]
fn a_write_is_sent_once_for_each_run_also_after_a_time_limit() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let results = Rc::new(Cell::new(0));
        let count = Rc::clone(&results);
        let save = write(api.function()).on_done(move |_| count.set(count.get() + 1));
        assert!(save.run("one"));
        assert!(!save.run("one"), "a double click");
        let call = api.next().unwrap();
        clock.advance(secs(3600));
        assert!(call.cancel.is_cancelled());
        assert_eq!(save.error().get(), Some(Failure::TimedOut));
        assert!(!save.running().get());
        assert_eq!(results.get(), 1);
        assert!(api.next().is_none(), "never sent again by itself");
        assert!(save.run("two"));
        assert!(save.error().get().is_none());
        assert_eq!(api.next().unwrap().input, "two");
    });
    owner.dispose();
}

#[test]
fn a_write_goes_on_when_its_dialog_closes_and_tells_nobody() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog
        .enter(|| write(api.function()).on_done(|_| panic!("the dialog is gone")))
        .unwrap();
    save.run("one");
    let call = api.next().unwrap();
    dialog.clear();
    assert!(!call.cancel.is_cancelled());
    call.answer(Ok(1));
    clock.run_due();
    owner.dispose();
}

#[test]
fn a_clock_that_ends_drops_the_write_that_nobody_ends() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let kept = Rc::clone(&held);
    let ((), owner) = scope(|| {
        let save = write(move |(), _| {
            let kept = Rc::clone(&kept);
            async move {
                std::future::pending::<()>().await;
                drop(kept);
                Ok::<(), ()>(())
            }
        });
        save.run(());
    });
    clock.run_due();
    owner.dispose();
    assert_eq!(Rc::strong_count(&held), 3, "it still runs");
    drop(clock);
    assert_eq!(Rc::strong_count(&held), 1);
}

#[test]
fn a_write_can_close_its_own_dialog_and_update_the_list() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let list = load(|| Some("list"), api.function());
        clock.run_due();
        api.next().unwrap().answer(Ok(1));
        clock.run_due();
        let dialog = scope_slot();
        let close = dialog.clone();
        let save = dialog.enter(|| {
            write(api.function()).on_done(move |result| {
                if let Ok(value) = result {
                    list.edit(|old| *old = *value);
                    list.reload();
                    close.clear();
                }
            })
        });
        save.unwrap().run("save");
        api.next().unwrap().answer(Ok(2));
        clock.run_due();
        assert_eq!(list.value().get(), Some(2));
        assert_eq!(api.next().unwrap().input, "list");
    });
    owner.dispose();
}

#[test]
fn a_test_answers_two_loads_in_the_order_it_wants() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        let agents = load(|| Some("agents"), api.function());
        clock.run_due();
        let (first, second) = (api.next().unwrap(), api.next().unwrap());
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!((tasks.value().get(), agents.value().get()), (None, Some(2)));
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(1));
    });
    owner.dispose();
}

#[test]
fn a_reader_never_sees_a_half_written_state() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || {
            let state = (tasks.value().get(), tasks.running().get());
            states.borrow_mut().push(state);
        });
        clock.run_due();
        api.next().unwrap().answer(Ok(1));
        clock.run_due();
        assert_eq!(*seen.borrow(), [(None, true), (Some(1), false)]);
    });
    owner.dispose();
}

#[test]
fn timers_run_in_the_order_they_are_due_and_one_can_start_another() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let (a, b, c) = (note.clone(), note.clone(), note.clone());
        timeout(secs(3), move || a(3));
        timeout(secs(1), move || {
            b(1);
            let next = b.clone();
            timeout(secs(1), move || next(2));
        });
        timeout(secs(3), move || c(4));
        clock.advance(secs(2));
        assert_eq!(*seen.borrow(), [1, 2]);
        clock.advance(secs(1));
        assert_eq!(*seen.borrow(), [1, 2, 3, 4]);
        timeout(secs(1), || panic!("its scope ends first"));
    });
    owner.dispose();
    clock.advance(secs(10));
}

#[test]
fn a_paused_timeout_keeps_the_time_left() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let notice = timeout(secs(6), move || note(1));
        clock.advance(secs(5));
        notice.pause();
        clock.advance(secs(60));
        notice.resume();
        clock.advance(Duration::from_millis(999));
        assert!(seen.borrow().is_empty());
        clock.advance(Duration::from_millis(1));
        assert_eq!(*seen.borrow(), [1]);
        notice.resume();
        clock.advance(secs(60));
        assert_eq!(seen.borrow().len(), 1);
        notice.restart();
        clock.advance(secs(6));
        assert_eq!(seen.borrow().len(), 2);
    });
    owner.dispose();
}

#[test]
fn a_cancel_hook_that_reloads_does_not_make_a_second_request() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function()).time_limit(secs(5));
        clock.run_due();
        let first = api.next().unwrap();
        first.cancel.on_cancel(move || messages.reload());
        select.set(Some("b"));
        clock.run_due();
        let second = api.next().unwrap();
        assert_eq!(second.input, "b");
        assert!(api.next().is_none(), "one request at a time");
        second.cancel.on_cancel(move || messages.reload());
        messages.reload();
        clock.advance(secs(5));
        assert!(messages.running().get());
        assert!(api.next().is_some());
        assert!(api.next().is_none(), "also after a time limit");
    });
    owner.dispose();
}

#[test]
fn a_cancel_hook_can_change_the_key_or_end_the_scope() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function()).time_limit(secs(5));
        clock.run_due();
        let call = api.next().unwrap();
        call.cancel.on_cancel(move || select.set(Some("b")));
        clock.advance(secs(5));
        assert_eq!(messages.error().get(), None, "the error was that of `a`");
        assert_eq!(api.next().unwrap().input, "b");

        let slot = scope_slot();
        let (key, set_key) = signal(Some("c"));
        slot.enter(|| load(move || key.get(), api.function()));
        clock.run_due();
        let close = slot.clone();
        api.next().unwrap().cancel.on_cancel(move || close.clear());
        set_key.set(Some("d"));
        clock.run_due();
        assert!(api.next().is_none());
    });
    owner.dispose();
}

#[test]
fn a_function_that_changes_its_own_key_loads_only_the_new_one() {
    let clock = TestClock::install();
    let calls = Api::new();
    let ((), owner) = scope(|| {
        let (selected, select) = signal(Some("old"));
        let api = calls.function();
        let messages = load(
            move || selected.get(),
            move |key, cancel| {
                if key == "old" {
                    select.set(Some("new"));
                }
                api(key, cancel)
            },
        );
        clock.run_due();
        let old = calls.next().unwrap();
        assert!(old.cancel.is_cancelled());
        old.answer(Ok(1));
        calls.next().unwrap().answer(Ok(2));
        clock.run_due();
        assert_eq!(messages.value().get(), Some(2));
        assert!(calls.next().is_none());
    });
    owner.dispose();
}

#[test]
fn a_finished_call_and_a_finished_timer_keep_nothing() {
    let clock = TestClock::install();
    let api = Api::new();
    let held = Rc::new(());
    let ((), owner) = scope(|| {
        load(|| Some("tasks"), api.function());
        clock.run_due();
        let call = api.next().unwrap();
        let (cancel, kept) = (call.cancel.clone(), Rc::clone(&held));
        cancel.on_cancel(move || drop(kept));
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(Rc::strong_count(&held), 1);
        cancel.on_cancel(|| panic!("the call is over"));
    });
    owner.dispose();

    // As in an event handler: no scope owns the timer.
    let kept = Rc::clone(&held);
    timeout(secs(1), move || assert_eq!(Rc::strong_count(&kept), 2));
    clock.advance(secs(1));
    assert_eq!(Rc::strong_count(&held), 1);
}

#[test]
fn an_edit_without_a_value_does_nothing() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        let call = api.next().unwrap();
        tasks.edit(|_| panic!("there is no value"));
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(1));
    });
    owner.dispose();
}

#[test]
fn a_write_that_runs_again_from_its_own_code_keeps_the_newer_state() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let slot = Rc::new(Cell::new(None));
        let (inner, again) = (Rc::clone(&slot), Rc::clone(&slot));
        let send = api.function();
        let save = write(move |input, cancel| {
            let nested = inner
                .get()
                .is_some_and(|save: request::Write<_, _, _>| save.run("no"));
            assert!(!nested, "it runs already");
            send(input, cancel)
        })
        .on_done(move |result| {
            if result.is_err() {
                assert!(again.get().unwrap().run("again"));
            }
        });
        slot.set(Some(save));
        save.run("one");
        api.next().unwrap().answer(Err("offline"));
        clock.run_due();
        assert_eq!((save.error().get(), save.running().get()), (None, true));
        api.next().unwrap().answer(Ok(1));
        clock.run_due();
        assert!(!save.running().get());
        slot.set(None);
    });
    owner.dispose();
}

#[test]
fn a_key_that_a_cancel_hook_changes_during_a_key_change_is_not_lost() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let (selected, select) = signal(Some("a"));
        load(move || selected.get(), api.function());
        clock.run_due();
        let call = api.next().unwrap();
        call.cancel.on_cancel(move || select.set(Some("c")));
        select.set(Some("b"));
        clock.run_due();
        assert_eq!(api.next().unwrap().input, "c");
        assert!(api.next().is_none());
        select.set(Some("d"));
        clock.run_due();
        assert_eq!(api.next().unwrap().input, "d", "it still follows the key");
    });
    owner.dispose();
}

#[test]
fn a_panic_leaves_the_clock_a_load_and_a_write_usable() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let save = write(|input, _| {
            assert_ne!(input, "bad", "simulated");
            async { Ok::<_, ()>(1) }
        });
        assert!(catch_unwind(AssertUnwindSafe(|| save.run("bad"))).is_err());
        assert!(save.run("good"));

        let broken = load(|| Some(()), |(), _| async { panic!("simulated") });
        let broken: request::Load<(), u32, ()> = broken.time_limit(secs(5));
        timeout(secs(1), || panic!("simulated"));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| clock.advance(secs(1)))).is_err());
        clock.advance(secs(5));
        assert_eq!(broken.error().get(), Some(Failure::TimedOut));
        assert!(!broken.running().get());
    });
    owner.dispose();
}
