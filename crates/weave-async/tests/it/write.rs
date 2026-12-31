//! `write` with the test clock (ADR 0028, decisions 21 to 26 and 49).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use weave_async::testing::{Call, Calls, TestClock, kept};
use weave_async::{Cancel, Failure, Write, load, write};
use weave_reactive::{batch, effect, scope, scope_slot, signal};

use crate::{log, secs};

type Answer = Result<u32, &'static str>;
type Api = Calls<&'static str, Answer>;
type State = (Option<u32>, Option<Failure<&'static str>>, bool);
type Save = Write<&'static str, u32, &'static str>;
type Told = Rc<RefCell<Vec<(&'static str, Result<u32, Failure<&'static str>>)>>>;

fn state(save: Save) -> State {
    (save.value().get(), save.error().get(), save.running().get())
}

fn next(api: &Api) -> Call<&'static str, Answer> {
    api.next().expect("a call")
}

/// Runs `test` in a scope, with a clock and the calls of the app.
fn with_clock(test: impl FnOnce(&TestClock, &Api)) {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| test(&clock, &api));
    owner.dispose();
}

/// A write that notes each `on_done`.
fn noting(api: &Api) -> (Save, Told) {
    let told = Told::default();
    let into = Rc::clone(&told);
    let save = write(api.function())
        .on_done(move |input, result| into.borrow_mut().push((*input, result.clone())));
    (save, told)
}

// Decision 22: `send` runs one time for each `run` that gives `true`.

#[test]
fn send_runs_one_time_for_each_run_that_gives_true() {
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        assert!(save.run("one"));
        assert!(!save.run("one"), "a double click");
        assert!(!save.run("other"), "another input too");
        next(api).answer(Ok(1));
        clock.run_due();
        assert!(api.next().is_none(), "one run, one call");
        assert!(save.run("two"));
        assert_eq!(next(api).input, "two");
        assert!(api.next().is_none());
    });
}

#[test]
fn send_is_never_called_again_after_a_time_limit_an_error_or_one_hour() {
    with_clock(|clock, api| {
        let (save, told) = noting(api);
        assert!(save.run("one"));
        let call = next(api);
        clock.advance(secs(60));
        assert!(call.cancel.is_cancelled());
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "no retry after a time limit");

        assert!(save.run("two"));
        next(api).answer(Err("offline"));
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "no retry after an error");

        assert!(save.run("three"));
        next(api).answer(Ok(3));
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "no second send after an answer");
        assert_eq!(told.borrow().len(), 3);
    });
}

#[test]
fn send_is_called_in_run_and_its_future_is_polled_in_the_next_step() {
    let clock = TestClock::install();
    let polled = Rc::new(Cell::new(false));
    let seen = Rc::clone(&polled);
    let ((), owner) = scope(|| {
        let calls = Rc::new(Cell::new(0));
        let count = Rc::clone(&calls);
        let save = write(move |(): (), _: Cancel| {
            count.set(count.get() + 1);
            let seen = Rc::clone(&seen);
            async move {
                seen.set(true);
                Ok::<u32, ()>(1)
            }
        });
        assert!(save.run(()));
        assert_eq!(calls.get(), 1, "called in run");
        assert!(!polled.get(), "not polled in run");
        clock.run_due();
        assert!(polled.get());
        assert_eq!(save.value().get(), Some(1));
    });
    owner.dispose();
}

#[test]
fn the_function_runs_with_no_reader_and_no_owner() {
    let clock = TestClock::install();
    let (read, set) = signal(0);
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    let ((), owner) = scope(|| {
        let save = write(move |(): (), _: Cancel| {
            // A read in `send` must not subscribe the effect that calls `run`.
            let _ = read.get();
            async { Ok::<u32, ()>(1) }
        });
        effect(move || {
            count.set(count.get() + 1);
            // Only the first run of the effect starts a write.
            if count.get() == 1 {
                save.run(());
            }
        });
        clock.run_due();
        set.set(1);
        assert_eq!(runs.get(), 1, "the effect did not read the signal");
    });
    owner.dispose();
}

// Decision 23: `run` gives `false` while the last one runs.

#[test]
fn run_during_a_run_gives_false_and_after_the_result_it_works_again() {
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        assert!(save.run("one"));
        assert!(!save.run("one"));
        next(api).answer(Ok(1));
        assert!(!save.run("again"), "the answer is not taken yet");
        clock.run_due();
        assert!(save.run("again"));
    });
}

#[test]
fn run_from_its_own_function_gives_false() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let own = Rc::new(Cell::new(None::<Save>));
        let inner = Rc::clone(&own);
        let send = api.function();
        let nested = Rc::new(Cell::new(None));
        let found = Rc::clone(&nested);
        let save = write(move |input, cancel| {
            found.set(inner.get().map(|save| save.run("no")));
            send(input, cancel)
        });
        own.set(Some(save));
        assert!(save.run("one"));
        assert_eq!(nested.get(), Some(false), "it runs already");
        assert_eq!(next(&api).input, "one");
        assert!(api.next().is_none());
        clock.run_due();
        own.set(None);
    });
    owner.dispose();
}

#[test]
fn run_from_on_done_works_and_the_state_is_that_of_the_new_run() {
    with_clock(|clock, api| {
        let own = Rc::new(Cell::new(None::<Save>));
        let again = Rc::clone(&own);
        let save = write(api.function()).on_done(move |_, result| {
            if result.is_err() {
                assert!(again.get().unwrap().run("again"));
            }
        });
        own.set(Some(save));
        save.run("one");
        next(api).answer(Err("offline"));
        clock.run_due();
        assert_eq!(state(save), (None, None, true), "the error is not written");
        let second = next(api);
        assert_eq!(second.input, "again");
        second.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
        own.set(None);
    });
}

// Decision 24: the state.

#[test]
fn run_clears_the_value_and_the_error_at_once_and_t_needs_no_partial_eq() {
    #[derive(Clone, Debug)]
    struct Saved(u32);

    let clock = TestClock::install();
    let calls = Calls::<u32, Result<Saved, &'static str>>::new();
    let ((), owner) = scope(|| {
        let save = write(calls.function());
        assert_eq!(
            (
                save.value().get().map(|s| s.0),
                save.error().get(),
                save.running().get()
            ),
            (None, None, false)
        );
        assert!(save.run(1));
        assert!(save.running().get(), "running starts in run, not in a step");
        clock.run_due();
        calls.next().unwrap().answer(Ok(Saved(7)));
        clock.run_due();
        assert_eq!(save.value().get().map(|s| s.0), Some(7));
        assert!(!save.running().get());

        assert!(save.run(2));
        assert!(
            save.value().get().is_none(),
            "the old value is gone at once"
        );
        calls.next().unwrap().answer(Err("no"));
        clock.run_due();
        assert_eq!(save.error().get(), Some(Failure::Failed("no")));

        assert!(save.run(3));
        assert!(
            save.error().get().is_none(),
            "the old error is gone at once"
        );
    });
    owner.dispose();
}

#[test]
fn the_state_rows_after_an_answer_an_error_and_a_time_limit() {
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        assert_eq!(state(save), (None, None, false));
        save.run("one");
        assert_eq!(state(save), (None, None, true));
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
        save.run("two");
        next(api).answer(Err("conflict"));
        clock.run_due();
        assert_eq!(
            state(save),
            (None, Some(Failure::Failed("conflict")), false)
        );
        save.run("three");
        clock.advance(secs(60));
        assert_eq!(state(save), (None, Some(Failure::TimedOut), false));
    });
}

#[test]
fn a_reader_of_the_state_never_sees_a_mix() {
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || states.borrow_mut().push(state(save)));
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        save.run("two");
        next(api).answer(Err("no"));
        clock.run_due();
        assert_eq!(
            *seen.borrow(),
            [
                (None, None, false),
                (None, None, true),
                (Some(1), None, false),
                (None, None, true),
                (None, Some(Failure::Failed("no")), false),
            ]
        );
    });
}

// Decision 25: `on_done`.

#[test]
fn on_done_gets_the_input_and_the_result_also_for_a_time_limit() {
    with_clock(|clock, api| {
        let (save, told) = noting(api);
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        save.run("two");
        next(api).answer(Err("conflict"));
        clock.run_due();
        save.run("three");
        clock.advance(secs(60));
        assert_eq!(
            *told.borrow(),
            [
                ("one", Ok(1)),
                ("two", Err(Failure::Failed("conflict"))),
                ("three", Err(Failure::TimedOut)),
            ]
        );
        clock.advance(secs(3600));
        assert_eq!(told.borrow().len(), 3, "once for each result");
    });
}

#[test]
fn on_done_runs_before_the_state_and_inside_its_batch() {
    with_clock(|clock, api| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&seen);
        let outside = Rc::new(Cell::new(None::<Save>));
        let inside = Rc::clone(&outside);
        let save = write(api.function()).on_done(move |_, _| {
            let save = inside.get().unwrap();
            // `running` is already false, `value` is written after `on_done`.
            into.borrow_mut()
                .push((save.running().get_untracked(), save.value().get_untracked()));
        });
        outside.set(Some(save));
        let states = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&states);
        effect(move || record.borrow_mut().push(state(save)));
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(*seen.borrow(), [(false, None)]);
        assert_eq!(
            *states.borrow(),
            [
                (None, None, false),
                (None, None, true),
                (Some(1), None, false)
            ],
            "one batch: no state with the value and running"
        );
        outside.set(None);
    });
}

#[test]
fn on_done_can_close_its_own_slot_and_reload_a_list() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let list = load(|| Some("list"), api.function());
        clock.run_due();
        next(&api).answer(Ok(1));
        clock.run_due();
        let dialog = scope_slot();
        let close = dialog;
        let save = dialog
            .enter(|| {
                write(api.function()).on_done(move |_, result| {
                    if let Ok(value) = result {
                        list.edit(|old| *old = *value);
                        list.reload();
                        close.clear();
                    }
                })
            })
            .unwrap();
        save.run("save");
        next(&api).answer(Ok(2));
        clock.run_due();
        assert_eq!(list.value().get(), Some(2));
        assert_eq!(next(&api).input, "list", "the reload runs");
        assert!(!save.run("again"), "the dialog is gone");
        // The write is over and has no handle: what is left is the list, with
        // its handle, its running request and the limit timer of that.
        assert_eq!(kept(), 3);
    });
    owner.dispose();
}

#[test]
fn on_done_does_not_run_after_the_end_of_its_scope() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog
        .enter(|| write(api.function()).on_done(|_, _| panic!("the dialog is gone")))
        .unwrap();
    save.run("one");
    let call = next(&api);
    dialog.clear();
    assert!(!call.cancel.is_cancelled(), "the call goes on");
    call.answer(Ok(1));
    clock.run_due();
    save.run("late");
    assert!(api.next().is_none(), "the old handle does nothing");
    assert_eq!(kept(), 0);
    owner.dispose();
}

#[test]
fn on_done_does_not_run_after_the_time_limit_of_a_write_whose_scope_ended() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog
        .enter(|| write(api.function()).on_done(|_, _| panic!("the dialog is gone")))
        .unwrap();
    save.run("one");
    let call = next(&api);
    dialog.clear();
    clock.advance(secs(60));
    assert!(call.cancel.is_cancelled(), "the limit still ends the call");
    assert_eq!(kept(), 0);
    owner.dispose();
}

#[test]
fn a_panic_in_on_done_does_not_silence_the_next_result() {
    with_clock(|clock, api| {
        let (seen, note) = log();
        let save = write(api.function()).on_done(move |input, result| {
            assert_ne!(*input, "bad", "simulated");
            note(*result.as_ref().unwrap());
        });
        save.run("bad");
        next(api).answer(Ok(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert!(save.run("good"));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(*seen.borrow(), [2]);
    });
}

// Decision 26: the end of the scope, and `cancel`.

#[test]
fn the_end_of_the_scope_does_not_cancel_the_call() {
    let clock = TestClock::install();
    let api = Api::new();
    let held = Rc::new(());
    let kept_there = Rc::clone(&held);
    let ((), owner) = scope(|| {
        let save = write(move |(): (), _: Cancel| {
            let held = Rc::clone(&kept_there);
            async move {
                std::future::pending::<()>().await;
                drop(held);
                Ok::<u32, ()>(1)
            }
        });
        save.run(());
    });
    let _ = &api;
    clock.run_due();
    owner.dispose();
    assert!(Rc::strong_count(&held) > 1, "it still runs");
    drop(clock);
    assert_eq!(Rc::strong_count(&held), 1, "the end of the clock drops it");
}

#[test]
fn a_write_goes_on_after_its_scope_to_its_answer_and_frees_everything() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog.enter(|| write(api.function())).unwrap();
    save.run("one");
    let call = next(&api);
    dialog.clear();
    assert!(!call.cancel.is_cancelled());
    // No handle: the dialog is gone. The future and its limit timer stay.
    assert_eq!(kept(), 2);
    call.answer(Ok(1));
    clock.run_due();
    assert_eq!(kept(), 0);
    owner.dispose();
}

#[test]
fn cancel_stops_the_call_and_run_works_again() {
    with_clock(|clock, api| {
        let (save, told) = noting(api);
        let (seen, note) = log();
        save.run("one");
        let call = next(api);
        let (first, second) = (note.clone(), note.clone());
        call.cancel.on_cancel(move || first(1));
        call.cancel.on_cancel(move || second(2));
        save.cancel();
        assert!(call.cancel.is_cancelled());
        assert_eq!(*seen.borrow(), [1, 2], "in the order they came");
        assert_eq!(state(save), (None, None, false));
        call.answer(Ok(9));
        clock.advance(secs(3600));
        assert_eq!(state(save), (None, None, false), "a late answer is dropped");
        assert!(told.borrow().is_empty(), "no on_done");
        assert!(save.run("two"), "run works again");
        assert_eq!(next(api).input, "two");
    });
}

#[test]
fn cancel_without_a_run_does_nothing() {
    with_clock(|_, api| {
        let (save, told) = noting(api);
        save.cancel();
        assert_eq!(state(save), (None, None, false));
        assert!(told.borrow().is_empty());
        save.run("one");
        next(api).answer(Ok(1));
        save.cancel();
    });
}

#[test]
fn cancel_does_nothing_after_the_end_of_the_scope() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog.enter(|| write(api.function())).unwrap();
    save.run("one");
    let call = next(&api);
    dialog.clear();
    save.cancel();
    assert!(!call.cancel.is_cancelled());
    call.answer(Ok(1));
    clock.run_due();
    owner.dispose();
}

#[test]
fn an_on_cancel_function_can_end_the_scope_or_call_run() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let save = dialog.enter(|| write(api.function())).unwrap();
    let nested = Rc::new(Cell::new(None));
    save.run("one");
    let call = next(&api);
    let (close, found) = (dialog, Rc::clone(&nested));
    call.cancel.on_cancel(move || {
        found.set(Some(save.run("inside")));
        close.clear();
    });
    save.cancel();
    assert_eq!(nested.get(), Some(false), "the call is not over yet");
    assert!(api.next().is_none());
    clock.run_due();
    assert_eq!(kept(), 0);
    owner.dispose();
}

#[test]
fn the_call_of_a_cancel_function_that_cancels_again_does_nothing() {
    with_clock(|_, api| {
        let (save, _) = noting(api);
        save.run("one");
        next(api).cancel.on_cancel(move || save.cancel());
        save.cancel();
        assert_eq!(state(save), (None, None, false));
    });
}

// Decision 31 to 33: the time limit.

#[test]
fn a_write_has_a_time_limit_of_60_seconds() {
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        save.run("one");
        let call = next(api);
        clock.advance(secs(60) - Duration::from_millis(1));
        assert_eq!(state(save), (None, None, true));
        clock.advance(Duration::from_millis(1));
        assert!(call.cancel.is_cancelled());
        assert_eq!(state(save), (None, Some(Failure::TimedOut), false));
    });
}

#[test]
fn time_limit_sets_the_limit_of_the_next_runs() {
    with_clock(|clock, api| {
        let save = write(api.function()).time_limit(secs(10));
        save.run("one");
        let call = next(api);
        clock.advance(secs(10));
        assert!(call.cancel.is_cancelled());
        assert_eq!(save.error().get(), Some(Failure::TimedOut));
        let save = save.time_limit(secs(20));
        save.run("two");
        let call = next(api);
        clock.advance(secs(19));
        assert!(!call.cancel.is_cancelled());
        clock.advance(secs(1));
        assert!(call.cancel.is_cancelled());
    });
}

#[test]
fn an_answer_in_the_same_step_as_the_limit_counts() {
    with_clock(|clock, api| {
        let save = write(api.function()).time_limit(secs(10));
        save.run("one");
        let call = next(api);
        clock.advance(secs(9));
        call.answer(Ok(1));
        clock.advance(secs(1));
        assert_eq!(state(save), (Some(1), None, false));
    });
}

#[test]
fn a_limit_of_max_is_none_and_keeps_no_timer() {
    with_clock(|clock, api| {
        let save = write(api.function()).time_limit(Duration::MAX);
        save.run("one");
        let call = next(api);
        // The handle and the future.
        assert_eq!(kept(), 2);
        clock.advance(secs(100_000));
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
    });
}

#[test]
fn a_future_that_wakes_itself_is_timed_out_at_its_limit() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let save = write(|(): (), _: Cancel| {
            std::future::poll_fn(|cx| {
                cx.waker().wake_by_ref();
                std::task::Poll::<Result<u32, ()>>::Pending
            })
        })
        .time_limit(Duration::ZERO);
        save.run(());
        clock.run_due();
        assert_eq!(save.error().get(), Some(Failure::TimedOut));
        assert!(!save.running().get());
    });
    owner.dispose();
}

// Decision 49: a panic.

#[test]
fn after_a_panic_in_the_function_run_works_again() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let save = write(|input: &'static str, _: Cancel| {
            assert_ne!(input, "bad", "simulated");
            async { Ok::<u32, ()>(1) }
        });
        assert!(catch_unwind(AssertUnwindSafe(|| save.run("bad"))).is_err());
        assert!(
            !save.running().get(),
            "no state of a run that never started"
        );
        assert!(save.run("good"));
        clock.run_due();
        assert_eq!(save.value().get(), Some(1));
        assert_eq!(kept(), 1, "no limit timer and no future from the panic");
    });
    owner.dispose();
}

#[test]
fn a_write_whose_future_panicked_is_timed_out_at_its_limit_and_runs_again() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let save: Write<(), u32, ()> =
            write(|(), _: Cancel| async { panic!("simulated") }).time_limit(secs(5));
        assert!(save.run(()));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert!(save.running().get());
        assert!(!save.run(()), "it is not over yet");
        clock.advance(secs(5));
        assert_eq!(save.error().get(), Some(Failure::TimedOut));
        assert!(!save.running().get());
        assert!(save.run(()));
    });
    owner.dispose();
}

// Decision 50: the server.

#[test]
fn without_a_clock_nothing_runs_and_run_gives_false() {
    let calls = Rc::new(Cell::new(0));
    let count = Rc::clone(&calls);
    let ((), owner) = scope(|| {
        let save: Write<u32, u32, ()> = write(move |_, _: Cancel| {
            count.set(count.get() + 1);
            async { Ok(1) }
        })
        .time_limit(secs(1))
        .on_done(|_, _| panic!("nothing runs"));
        assert!(!save.run(1));
        save.cancel();
        assert_eq!(
            (save.value().get(), save.error().get(), save.running().get()),
            (None, None, false)
        );
    });
    owner.dispose();
    assert_eq!(calls.get(), 0);
    assert_eq!(kept(), 0);
}

// What stays.

#[test]
fn a_finished_write_keeps_only_its_handle() {
    with_clock(|clock, api| {
        let held = Rc::new(());
        let (save, _) = noting(api);
        save.run("one");
        let call = next(api);
        let (cancel, there) = (call.cancel.clone(), Rc::clone(&held));
        cancel.on_cancel(move || drop(there));
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(Rc::strong_count(&held), 1, "the functions are dropped");
        assert_eq!(kept(), 1);
        cancel.on_cancel(|| panic!("the call is over"));
        assert!(!cancel.is_cancelled());
    });
}

#[test]
fn a_write_outside_a_scope_stays() {
    let clock = TestClock::install();
    let api = Api::new();
    let (save, _) = noting(&api);
    save.run("one");
    next(&api).answer(Ok(1));
    clock.run_due();
    assert_eq!(state(save), (Some(1), None, false));
    assert_eq!(kept(), 1);
}

#[test]
fn a_handle_can_be_cloned_and_used_from_a_batch() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    with_clock(|clock, api| {
        let (save, _) = noting(api);
        let copy = cloned(&save);
        assert!(batch(|| copy.run("one")));
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
    });
}

#[test]
fn the_function_can_be_a_boxed_future() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let save = write(
            |n: u32, _: Cancel| -> Pin<Box<dyn Future<Output = Result<u32, ()>>>> {
                Box::pin(async move { Ok(n + 1) })
            },
        );
        save.run(1);
        clock.run_due();
        assert_eq!(save.value().get(), Some(2));
    });
    owner.dispose();
}
