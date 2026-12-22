//! `write_each` with the test clock (ADR 0028, decisions 23 and 25 to 26).

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_async::testing::{Call, Calls, TestClock, kept};
use weave_async::{Cancel, Failure, WriteEach, write_each};
use weave_reactive::{effect, scope, scope_slot};

use crate::{log, secs};

/// What to do with which task.
type Decision = (&'static str, &'static str);
type Answer = Result<u32, &'static str>;
type Api = Calls<Decision, Answer>;
type Decide = WriteEach<&'static str, Decision, u32, &'static str>;
type Told = Rc<RefCell<Vec<(Decision, Result<u32, Failure<&'static str>>)>>>;

fn task(decision: &Decision) -> &'static str {
    decision.0
}

fn next(api: &Api) -> Call<Decision, Answer> {
    api.next().expect("a call")
}

/// Runs `test` in a scope, with a clock and the calls of the app.
fn with_clock(test: impl FnOnce(&TestClock, &Api)) {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| test(&clock, &api));
    owner.dispose();
}

/// A write for each task that notes each `on_done`.
fn noting(api: &Api) -> (Decide, Told) {
    let told = Told::default();
    let into = Rc::clone(&told);
    let decide = write_each(task, api.function())
        .on_done(move |input, result| into.borrow_mut().push((*input, result.clone())));
    (decide, told)
}

// Decision 23: one key runs once at a time, different keys run together.

#[test]
fn two_keys_run_together_and_one_key_runs_once_at_a_time() {
    with_clock(|clock, api| {
        let (decide, _) = noting(api);
        assert!(decide.run(("t1", "approve")));
        assert!(decide.run(("t2", "reject")), "another key does not wait");
        assert!(!decide.run(("t1", "approve")), "a double click");
        assert!(
            !decide.run(("t1", "cancel")),
            "the same task, another input"
        );
        let (first, second) = (next(api), next(api));
        assert!(api.next().is_none(), "two runs, two calls");
        assert_eq!(
            (first.input, second.input),
            (("t1", "approve"), ("t2", "reject"))
        );
        second.answer(Ok(2));
        clock.run_due();
        assert!(!decide.run(("t1", "approve")), "t1 still runs");
        assert!(decide.run(("t2", "reject")), "t2 is free again");
        assert_eq!(next(api).input, ("t2", "reject"));
    });
}

#[test]
fn running_of_a_key_gives_its_input_and_none_after_its_result() {
    with_clock(|clock, api| {
        let (decide, _) = noting(api);
        assert_eq!(decide.running(&"t1"), None);
        decide.run(("t1", "approve"));
        decide.run(("t2", "reject"));
        assert_eq!(decide.running(&"t1"), Some(("t1", "approve")));
        assert_eq!(decide.running(&"t2"), Some(("t2", "reject")));
        assert_eq!(decide.running(&"t3"), None);
        let (first, second) = (next(api), next(api));
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(decide.running(&"t1"), None);
        assert!(decide.running(&"t2").is_some());
        second.answer(Err("conflict"));
        clock.run_due();
        assert_eq!(decide.running(&"t2"), None);
    });
}

#[test]
fn an_effect_that_reads_running_of_a_key_runs_again() {
    let clock = TestClock::install();
    let api = Api::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (decide, owner) = scope(|| {
        let decide = write_each(task, api.function());
        let states = Rc::clone(&seen);
        effect(move || {
            states
                .borrow_mut()
                .push(decide.running(&"t1").map(|(_, action)| action));
        });
        decide
    });
    decide.run(("t1", "approve"));
    assert_eq!(*seen.borrow(), [None, Some("approve")]);
    next(&api).answer(Ok(1));
    clock.run_due();
    assert_eq!(*seen.borrow(), [None, Some("approve"), None]);
    owner.dispose();
}

// Decision 22: `send` runs once for each `run` that gives `true`.

#[test]
fn send_is_never_called_again_after_a_time_limit_an_error_or_one_hour() {
    with_clock(|clock, api| {
        let (decide, _) = noting(api);
        assert!(decide.run(("t1", "a")));
        let call = next(api);
        clock.advance(secs(60));
        assert!(call.cancel.is_cancelled());
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "no retry after a time limit");

        assert!(decide.run(("t1", "b")));
        next(api).answer(Err("offline"));
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "no retry after an error");
        assert!(decide.run(("t1", "c")), "the key is free");
        assert_eq!(next(api).input, ("t1", "c"));
    });
}

#[test]
fn the_function_runs_in_run_and_its_future_in_the_next_step() {
    let clock = TestClock::install();
    let polled = Rc::new(Cell::new(false));
    let seen = Rc::clone(&polled);
    let ((), owner) = scope(|| {
        let decide = write_each(
            |n: &u32| *n,
            move |_: u32, _: Cancel| {
                let seen = Rc::clone(&seen);
                async move {
                    seen.set(true);
                    Ok::<u32, ()>(1)
                }
            },
        );
        assert!(decide.run(1));
        assert!(!polled.get());
        clock.run_due();
        assert!(polled.get());
        assert_eq!(decide.running(&1), None);
    });
    owner.dispose();
}

// Decision 25: `on_done`.

#[test]
fn on_done_gets_the_input_and_the_result_also_for_a_time_limit() {
    with_clock(|clock, api| {
        let (decide, told) = noting(api);
        decide.run(("t1", "approve"));
        decide.run(("t2", "reject"));
        let (first, second) = (next(api), next(api));
        second.answer(Err("conflict"));
        clock.run_due();
        clock.advance(secs(60));
        assert!(first.cancel.is_cancelled());
        assert_eq!(
            *told.borrow(),
            [
                (("t2", "reject"), Err(Failure::Failed("conflict"))),
                (("t1", "approve"), Err(Failure::TimedOut)),
            ],
            "the input says which one, also after a time limit"
        );
        clock.advance(secs(3600));
        assert_eq!(told.borrow().len(), 2, "once for each result");
    });
}

#[test]
fn run_from_its_own_function_gives_false() {
    let clock = TestClock::install();
    let api = Api::new();
    let ((), owner) = scope(|| {
        let own = Rc::new(Cell::new(None::<Decide>));
        let inner = Rc::clone(&own);
        let nested = Rc::new(Cell::new(None));
        let found = Rc::clone(&nested);
        let send = api.function();
        let decide = write_each(task, move |input: Decision, cancel| {
            found.set(inner.get().map(|decide| decide.run(input)));
            send(input, cancel)
        });
        own.set(Some(decide));
        assert!(decide.run(("t1", "approve")));
        assert_eq!(nested.get(), Some(false), "it runs already");
        assert_eq!(next(&api).input, ("t1", "approve"));
        assert!(api.next().is_none());
        clock.run_due();
        own.set(None);
    });
    owner.dispose();
}

#[test]
fn run_from_on_done_works_and_running_is_that_of_the_new_run() {
    with_clock(|clock, api| {
        let own = Rc::new(Cell::new(None::<Decide>));
        let again = Rc::clone(&own);
        let decide = write_each(task, api.function()).on_done(move |input, result| {
            if result.is_err() {
                assert!(again.get().unwrap().run((input.0, "again")));
            }
        });
        own.set(Some(decide));
        assert!(decide.run(("t1", "approve")));
        next(api).answer(Err("offline"));
        clock.run_due();
        assert_eq!(decide.running(&"t1"), Some(("t1", "again")));
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(decide.running(&"t1"), None);
        own.set(None);
    });
}

#[test]
fn a_panic_in_the_function_frees_the_key() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let decide = write_each(task, |input: Decision, _: Cancel| {
            assert_ne!(input.1, "bad", "simulated");
            async { Ok::<u32, ()>(1) }
        });
        assert!(catch_unwind(AssertUnwindSafe(|| decide.run(("t1", "bad")))).is_err());
        assert_eq!(decide.running(&"t1"), None);
        assert!(decide.run(("t1", "good")));
        clock.run_due();
        assert_eq!(decide.running(&"t1"), None);
        assert_eq!(kept(), 1, "only the handle");
    });
    owner.dispose();
}

#[test]
fn a_future_that_panicked_is_timed_out_at_its_limit_and_frees_the_key() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let decide: WriteEach<u32, u32, u32, ()> =
            write_each(|n: &u32| *n, |_, _: Cancel| async { panic!("simulated") })
                .time_limit(secs(5))
                .on_done(move |_, result| {
                    assert_eq!(*result, Err(Failure::TimedOut));
                    note(1);
                });
        assert!(decide.run(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert!(!decide.run(1), "it is not over yet");
        clock.advance(secs(5));
        assert_eq!(*seen.borrow(), [1]);
        assert!(decide.run(1));
    });
    owner.dispose();
}

#[test]
fn a_panic_in_on_done_frees_the_key_and_does_not_lose_the_other_answer() {
    with_clock(|clock, api| {
        let (seen, note) = log();
        let decide = write_each(task, api.function()).on_done(move |(task, _), result| {
            assert_ne!(*task, "t1", "simulated");
            note(*result.as_ref().unwrap());
        });
        decide.run(("t1", "approve"));
        decide.run(("t2", "approve"));
        next(api).answer(Ok(1));
        next(api).answer(Ok(2));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        clock.run_due();
        assert_eq!(*seen.borrow(), [2], "not a time limit");
        assert_eq!(decide.running(&"t2"), None);
        assert_eq!(decide.running(&"t1"), None);
        assert!(decide.run(("t1", "again")));
    });
}

// Decision 23 and 26: the scope.

#[test]
fn an_item_that_leaves_the_list_does_not_stop_its_write() {
    let clock = TestClock::install();
    let api = Api::new();
    let told = Told::default();
    let into = Rc::clone(&told);
    // The write is made in the island, an item has a scope of its own.
    let (decide, island) = scope(|| {
        write_each(task, api.function())
            .on_done(move |input, result| into.borrow_mut().push((*input, result.clone())))
    });
    let (_, item) = scope(|| decide.run(("t1", "approve")));
    let call = next(&api);
    item.dispose();
    assert!(
        !call.cancel.is_cancelled(),
        "the item is gone, the write goes on"
    );
    assert_eq!(decide.running(&"t1"), Some(("t1", "approve")));
    call.answer(Err("conflict"));
    clock.run_due();
    assert_eq!(
        *told.borrow(),
        [(("t1", "approve"), Err(Failure::Failed("conflict")))]
    );
    island.dispose();
}

#[test]
fn the_end_of_the_scope_does_not_cancel_the_call_and_tells_nobody() {
    let clock = TestClock::install();
    let api = Api::new();
    let (decide, owner) =
        scope(|| write_each(task, api.function()).on_done(|_, _| panic!("the island is gone")));
    decide.run(("t1", "approve"));
    let call = next(&api);
    owner.dispose();
    assert!(!call.cancel.is_cancelled());
    assert!(
        !decide.run(("t2", "approve")),
        "the old handle does nothing"
    );
    assert!(api.next().is_none());
    call.answer(Ok(1));
    clock.run_due();
    assert_eq!(kept(), 0);
}

#[test]
fn the_limit_of_a_write_whose_scope_ended_still_ends_the_call() {
    let clock = TestClock::install();
    let api = Api::new();
    let (decide, owner) =
        scope(|| write_each(task, api.function()).on_done(|_, _| panic!("the island is gone")));
    decide.run(("t1", "approve"));
    let call = next(&api);
    owner.dispose();
    clock.advance(secs(60));
    assert!(call.cancel.is_cancelled());
    assert_eq!(kept(), 0);
}

#[test]
fn a_clock_that_ends_drops_the_write_that_nobody_ends() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let kept_there = Rc::clone(&held);
    let ((), owner) = scope(|| {
        let decide = write_each(
            |n: &u32| *n,
            move |_: u32, _: Cancel| {
                let held = Rc::clone(&kept_there);
                async move {
                    std::future::pending::<()>().await;
                    drop(held);
                    Ok::<u32, ()>(1)
                }
            },
        );
        decide.run(1);
    });
    clock.run_due();
    owner.dispose();
    assert!(Rc::strong_count(&held) > 1, "it still runs");
    drop(clock);
    assert_eq!(Rc::strong_count(&held), 1);
}

#[test]
fn a_slot_for_the_write_ends_with_its_owner_and_run_does_nothing_after() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let decide = dialog.enter(|| write_each(task, api.function())).unwrap();
    assert!(decide.run(("t1", "approve")));
    dialog.clear();
    assert!(!decide.run(("t2", "approve")));
    assert_eq!(next(&api).input, ("t1", "approve"));
    assert!(api.next().is_none());
    clock.run_due();
    owner.dispose();
}

// Decision 26: `cancel(&key)`.

#[test]
fn cancel_of_a_key_stops_only_this_key() {
    with_clock(|clock, api| {
        let (decide, told) = noting(api);
        let (seen, note) = log();
        decide.run(("t1", "approve"));
        decide.run(("t2", "reject"));
        let (first, second) = (next(api), next(api));
        let (one, two) = (note.clone(), note.clone());
        first.cancel.on_cancel(move || one(1));
        first.cancel.on_cancel(move || two(2));
        decide.cancel(&"t1");
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled(), "another key goes on");
        assert_eq!(*seen.borrow(), [1, 2], "in the order they came");
        assert_eq!(decide.running(&"t1"), None);
        assert_eq!(decide.running(&"t2"), Some(("t2", "reject")));
        first.answer(Ok(9));
        clock.advance(secs(3600).saturating_sub(secs(60)));
        assert!(told.borrow().iter().all(|(input, _)| input.0 == "t2"));
        assert!(decide.run(("t1", "again")), "run works again");
        assert_eq!(next(api).input, ("t1", "again"));
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!(told.borrow().len(), 1, "no on_done for the cancelled one");
        assert_eq!(told.borrow()[0].0, ("t2", "reject"));
    });
}

#[test]
fn cancel_of_a_key_without_a_run_or_after_the_scope_does_nothing() {
    let clock = TestClock::install();
    let api = Api::new();
    let (decide, owner) = scope(|| write_each(task, api.function()));
    decide.cancel(&"t1");
    decide.run(("t1", "approve"));
    let call = next(&api);
    decide.cancel(&"other");
    assert!(!call.cancel.is_cancelled());
    owner.dispose();
    decide.cancel(&"t1");
    assert!(
        !call.cancel.is_cancelled(),
        "after the scope it does nothing"
    );
    call.answer(Ok(1));
    clock.run_due();
}

#[test]
fn an_on_cancel_function_can_end_the_scope_or_cancel_again() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    let decide = dialog.enter(|| write_each(task, api.function())).unwrap();
    decide.run(("t1", "approve"));
    let nested = Rc::new(Cell::new(None));
    let call = next(&api);
    let (close, found) = (dialog.clone(), Rc::clone(&nested));
    call.cancel.on_cancel(move || {
        decide.cancel(&"t1");
        found.set(Some(decide.run(("t1", "inside"))));
        close.clear();
    });
    decide.cancel(&"t1");
    assert_eq!(nested.get(), Some(false), "the call is not over yet");
    assert!(api.next().is_none());
    clock.run_due();
    assert_eq!(kept(), 0);
    owner.dispose();
}

// Decision 50: the server.

#[test]
fn without_a_clock_nothing_runs_and_run_gives_false() {
    let calls = Rc::new(Cell::new(0));
    let count = Rc::clone(&calls);
    let ((), owner) = scope(|| {
        let decide: WriteEach<u32, u32, u32, ()> = write_each(
            |n: &u32| *n,
            move |_, _: Cancel| {
                count.set(count.get() + 1);
                async { Ok(1) }
            },
        )
        .time_limit(secs(1))
        .on_done(|_, _| panic!("nothing runs"));
        assert!(!decide.run(1));
        decide.cancel(&1);
        assert_eq!(decide.running(&1), None);
    });
    owner.dispose();
    assert_eq!(calls.get(), 0);
    assert_eq!(kept(), 0);
}

#[test]
fn the_time_limit_is_60_seconds_and_can_be_set() {
    with_clock(|clock, api| {
        let decide = write_each(task, api.function());
        decide.run(("t1", "approve"));
        let call = next(api);
        clock.advance(secs(59));
        assert!(!call.cancel.is_cancelled());
        clock.advance(secs(1));
        assert!(call.cancel.is_cancelled());

        let decide = decide.time_limit(secs(10));
        decide.run(("t1", "approve"));
        let call = next(api);
        clock.advance(secs(10));
        assert!(call.cancel.is_cancelled());

        let decide = decide.time_limit(std::time::Duration::MAX);
        decide.run(("t1", "approve"));
        let call = next(api);
        clock.advance(secs(100_000));
        assert!(!call.cancel.is_cancelled());
        assert_eq!(decide.running(&"t1"), Some(("t1", "approve")));
    });
}

#[test]
fn a_finished_write_each_keeps_only_its_handle_and_can_be_cloned() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    with_clock(|clock, api| {
        let (decide, _) = noting(api);
        let copy = cloned(&decide);
        copy.run(("t1", "approve"));
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(kept(), 1);
        assert_eq!(decide.running(&"t1"), None);
    });
}
