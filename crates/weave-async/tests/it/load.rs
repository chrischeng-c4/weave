//! `load`, `Cancel` and `Calls` with the test clock (ADR 0028, decisions 8 to
//! 20, 27 to 33 and 47).

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use weave_async::testing::{Calls, TestClock, kept};
use weave_async::{Cancel, Failure, Load, load, timeout};
use weave_reactive::{ReadSignal, ScopeSlot, effect, scope, scope_slot, signal};

use crate::{Answer, log, millis, next, secs, with_clock};

type Api = Calls<&'static str, Answer>;
type State = (Option<u32>, Option<Failure<&'static str>>, bool);

const OFFLINE: Option<Failure<&str>> = Some(Failure::Failed("offline"));

fn state(load: Load<&'static str, u32, &'static str>) -> State {
    (load.value().get(), load.error().get(), load.running().get())
}

/// Runs what is due, and answers the call that then waits.
fn answer(clock: &TestClock, api: &Api, result: Answer) {
    clock.run_due();
    next(api).answer(result);
    clock.run_due();
}

// Decision 8: one test for each row of the table.

#[test]
fn row_1_no_key_is_nothing_to_load() {
    with_clock(|clock, api| {
        let none = load(|| None, api.function());
        clock.advance(secs(60));
        assert_eq!(state(none), (None, None, false));
        none.reload();
        none.edit(|_| panic!("there is no value"));
        clock.run_due();
        assert_eq!(state(none), (None, None, false));
        assert!(api.next().is_none());
    });
}

#[test]
fn row_2_the_first_load() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        assert_eq!(state(tasks), (None, None, true));
        assert!(api.next().is_none(), "no request while the island is built");
        clock.run_due();
        assert_eq!(next(api).input, "tasks");
        assert_eq!(state(tasks), (None, None, true));
    });
}

#[test]
fn row_3_the_first_load_failed() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Err("offline"));
        assert_eq!(state(tasks), (None, OFFLINE, false));
        clock.advance(secs(600));
        assert!(api.next().is_none(), "no retry by default");
    });
}

#[test]
fn row_4_it_failed_and_a_new_try_runs() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Err("offline"));
        tasks.reload();
        assert_eq!(state(tasks), (None, OFFLINE, true));
        clock.run_due();
        next(api);
        assert_eq!(state(tasks), (None, OFFLINE, true));
    });
}

#[test]
fn row_5_up_to_date() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        assert_eq!(state(tasks), (Some(1), None, false));
    });
}

#[test]
fn row_6_old_data_and_a_reload_runs() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        clock.run_due();
        assert_eq!(state(tasks), (Some(1), None, true));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(tasks), (Some(2), None, false));
    });
}

#[test]
fn row_7_old_data_and_the_last_reload_failed() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Err("offline"));
        assert_eq!(state(tasks), (Some(1), OFFLINE, false));
    });
}

#[test]
fn row_8_old_data_a_failed_reload_and_a_new_one_runs() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Err("offline"));
        tasks.reload();
        clock.run_due();
        assert_eq!(state(tasks), (Some(1), OFFLINE, true));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(tasks), (Some(2), None, false));
    });
}

#[test]
fn a_reader_of_the_state_never_sees_a_mix() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let tasks = load(move || selected.get(), api.function());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || states.borrow_mut().push(state(tasks)));
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Err("offline"));
        select.set(Some("b"));
        answer(clock, api, Ok(2));
        assert_eq!(
            *seen.borrow(),
            [
                (None, None, true),
                (Some(1), None, false),
                (Some(1), None, true),
                (Some(1), OFFLINE, false),
                (None, None, true),
                (Some(2), None, false),
            ]
        );
    });
}

#[test]
fn an_equal_answer_writes_no_value() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        let (seen, note) = log();
        effect(move || note(tasks.value().get().unwrap_or(0)));
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Ok(1));
        assert_eq!(*seen.borrow(), [0, 1]);
    });
}

// Keys.

#[test]
fn another_key_cancels_forgets_the_value_and_drops_the_old_answer() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function());
        answer(clock, api, Ok(1));
        messages.reload();
        clock.run_due();
        let old = next(api);
        select.set(Some("b"));
        assert!(old.cancel.is_cancelled());
        assert_eq!(state(messages), (None, None, true));
        old.answer(Ok(9));
        clock.run_due();
        assert_eq!(state(messages), (None, None, true), "a late answer");
        let second = next(api);
        assert_eq!(second.input, "b");
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!(state(messages), (Some(2), None, false));
    });
}

#[test]
fn the_same_key_does_nothing_and_none_clears_the_state() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function());
        answer(clock, api, Ok(1));
        select.set(Some("a"));
        clock.run_due();
        assert!(api.next().is_none(), "the same key is no trigger");
        messages.reload();
        answer(clock, api, Err("offline"));
        select.set(None);
        assert_eq!(state(messages), (None, None, false));
        clock.run_due();
        assert!(api.next().is_none());
        select.set(Some("a"));
        assert_eq!(state(messages), (None, None, true));
    });
}

#[test]
fn the_key_runs_one_time_and_looks_again_after_it_ended_a_call() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let (runs, note) = log();
        load(
            move || {
                note(1);
                selected.get()
            },
            api.function(),
        );
        assert_eq!(runs.borrow().len(), 1);
        // No request runs yet: no code of the app can write the key.
        select.set(Some("b"));
        assert_eq!(runs.borrow().len(), 2);
        clock.run_due();
        // The change cancels a request, which runs code of the app.
        select.set(Some("c"));
        assert_eq!(runs.borrow().len(), 4);
    });
}

#[test]
fn another_key_before_the_request_starts_loads_only_the_new_one() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        load(move || selected.get(), api.function());
        select.set(Some("b"));
        clock.run_due();
        assert_eq!(next(api).input, "b");
        assert!(api.next().is_none());
    });
}

// Triggers.

#[test]
fn five_triggers_during_a_request_give_one_more_and_the_first_answer_is_used() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        let first = next(api);
        for _ in 0..5 {
            tasks.reload();
        }
        clock.run_due();
        assert!(api.next().is_none(), "one request at a time");
        assert!(!first.cancel.is_cancelled());
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(tasks), (Some(1), None, true));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(tasks), (Some(2), None, false));
        assert!(api.next().is_none(), "five triggers, one request");
    });
}

#[test]
fn with_a_trigger_in_each_step_answers_still_arrive() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        for number in 0..10 {
            tasks.reload();
            clock.run_due();
            tasks.reload();
            next(api).answer(Ok(number));
            tasks.reload();
            clock.run_due();
            assert_eq!(tasks.value().get(), Some(number));
            assert!(tasks.running().get());
        }
    });
}

#[test]
fn triggers_in_one_step_join() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        tasks.reload();
        clock.run_due();
        next(api);
        assert!(api.next().is_none());
    });
}

#[test]
fn gather_waits_from_the_first_trigger() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).gather(secs(2));
        clock.run_due();
        next(api).answer(Ok(0));
        clock.run_due();
        tasks.reload();
        assert!(tasks.running().get());
        clock.advance(secs(1));
        tasks.reload();
        clock.advance(millis(999));
        assert!(api.next().is_none());
        clock.advance(millis(1));
        next(api);
        assert!(api.next().is_none());
    });
}

#[test]
fn gather_after_a_request_counts_from_the_first_trigger_during_it() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).gather(secs(10));
        clock.run_due();
        let first = next(api);
        clock.advance(secs(1));
        tasks.reload();
        clock.advance(secs(3));
        tasks.reload();
        first.answer(Ok(1));
        clock.advance(secs(6) + millis(999));
        assert!(api.next().is_none(), "the window began at the second 1");
        clock.advance(millis(1));
        let second = next(api);

        tasks.reload();
        clock.advance(secs(20));
        second.answer(Ok(2));
        clock.run_due();
        next(api);
    });
}

#[test]
fn gather_does_not_hold_the_first_load_or_another_key() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function()).gather(secs(30));
        answer(clock, api, Ok(1));
        messages.reload();
        select.set(Some("b"));
        clock.run_due();
        assert_eq!(next(api).input, "b");
        clock.advance(secs(29));
        assert!(api.next().is_none(), "the window of `a` is gone");
    });
}

// Code of the app that runs at the end of a call.

#[test]
fn an_on_cancel_function_that_reloads_makes_no_second_request() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function()).time_limit(secs(5));
        clock.run_due();
        next(api).cancel.on_cancel(move || messages.reload());
        select.set(Some("b"));
        clock.run_due();
        let second = next(api);
        assert_eq!(second.input, "b");
        assert!(api.next().is_none(), "one request at a time");

        second.cancel.on_cancel(move || messages.reload());
        messages.reload();
        clock.advance(secs(5));
        assert_eq!(state(messages), (None, Some(Failure::TimedOut), true));
        next(api);
        assert!(api.next().is_none(), "also after a time limit");
    });
}

#[test]
fn an_on_cancel_function_that_changes_the_key_gets_no_error_of_the_old_one() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function()).time_limit(secs(5));
        clock.run_due();
        next(api).cancel.on_cancel(move || select.set(Some("b")));
        clock.advance(secs(5));
        assert_eq!(state(messages), (None, None, true));
        assert_eq!(next(api).input, "b");
        assert!(api.next().is_none());
    });
}

#[test]
fn a_key_that_an_on_cancel_function_changes_during_a_key_change_is_not_lost() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        load(move || selected.get(), api.function());
        clock.run_due();
        next(api).cancel.on_cancel(move || select.set(Some("c")));
        select.set(Some("b"));
        clock.run_due();
        assert_eq!(next(api).input, "c");
        assert!(api.next().is_none());
        select.set(Some("d"));
        clock.run_due();
        assert_eq!(next(api).input, "d", "it still follows the key");
    });
}

#[test]
fn an_on_cancel_function_can_end_the_scope() {
    with_clock(|clock, api| {
        let slot = scope_slot();
        let (key, set_key) = signal(Some("a"));
        // By another key, by the time limit and by an edit.
        for way in 0..3 {
            set_key.set(Some("a"));
            let messages = slot
                .enter(|| load(move || key.get(), api.function()).time_limit(secs(5)))
                .unwrap();
            answer(clock, api, Ok(1));
            messages.reload();
            clock.run_due();
            next(api).cancel.on_cancel(move || slot.clear());
            match way {
                0 => set_key.set(Some("b")),
                1 => clock.advance(secs(5)),
                _ => messages.edit(|_| panic!("the scope ended first")),
            }
            clock.run_due();
            assert!(api.next().is_none(), "way {way}");
            messages.reload();
            clock.run_due();
            assert!(api.next().is_none(), "way {way}");
        }
    });
}

/// Closes its dialog when it is dropped, after `armed` is set. Two with the
/// same number are equal.
#[derive(Clone)]
struct Closes {
    number: u32,
    armed: Rc<Cell<bool>>,
    dialog: ScopeSlot,
}

impl PartialEq for Closes {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

impl Drop for Closes {
    fn drop(&mut self) {
        if self.armed.get() {
            self.dialog.clear();
        }
    }
}

/// What comes after the first answer of a load.
enum Then {
    /// The drop of the old answer, or of an equal new one, closes the dialog.
    Answer(Answer),
    /// The drop of the old answer closes the dialog.
    Key,
    /// The drop of the old key closes the dialog.
    KeyThatCloses,
}

/// A load in a dialog gets `before` and then `then`, which closes the dialog.
fn an_old_part_that_closes_the_dialog(before: Answer, then: Then) {
    with_clock(|clock, api: &Api| {
        let (selected, select) = signal(1);
        let dialog = scope_slot();
        let make = |armed: &Rc<Cell<bool>>| {
            let armed = Rc::clone(armed);
            move |number| Closes {
                number,
                armed: Rc::clone(&armed),
                dialog,
            }
        };
        let (key_armed, armed) = (Rc::default(), Rc::default());
        let (key, make, function) = (make(&key_armed), make(&armed), api.function());
        let messages: Load<Closes, Closes, Closes> = dialog
            .enter(|| {
                load(
                    move || Some(key(selected.get())),
                    move |_, cancel| {
                        let (make, answer) = (make.clone(), function("key", cancel));
                        async move { answer.await.map(&make).map_err(|_| make(0)) }
                    },
                )
            })
            .unwrap();
        answer(clock, api, before);
        assert_eq!(messages.value().with(Option::is_some), before.is_ok());
        assert_eq!(messages.error().with(Option::is_some), before.is_err());
        match then {
            Then::Answer(after) => {
                messages.reload();
                clock.run_due();
                next(api).answer(after);
                armed.set(true);
                clock.run_due();
            }
            Then::Key => {
                armed.set(true);
                select.set(2);
            }
            Then::KeyThatCloses => {
                key_armed.set(true);
                select.set(2);
            }
        }
        messages.reload();
        clock.run_due();
        assert!(api.next().is_none(), "the scope is gone");
    });
}

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_at_another_key() {
    an_old_part_that_closes_the_dialog(Ok(1), Then::Key);
}

#[test]
fn the_drop_of_an_old_error_can_end_the_scope_at_another_key() {
    an_old_part_that_closes_the_dialog(Err("offline"), Then::Key);
}

#[test]
fn the_drop_of_an_old_key_can_end_the_scope() {
    an_old_part_that_closes_the_dialog(Ok(1), Then::KeyThatCloses);
}

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_at_an_answer() {
    an_old_part_that_closes_the_dialog(Ok(1), Then::Answer(Ok(2)));
}

#[test]
fn the_drop_of_an_equal_answer_can_end_the_scope() {
    an_old_part_that_closes_the_dialog(Ok(1), Then::Answer(Ok(1)));
}

#[test]
fn the_drop_of_an_old_error_can_end_the_scope_at_an_answer() {
    an_old_part_that_closes_the_dialog(Err("offline"), Then::Answer(Ok(1)));
}

#[test]
fn the_drop_of_an_old_error_can_end_the_scope_at_another_error() {
    an_old_part_that_closes_the_dialog(Err("offline"), Then::Answer(Err("offline")));
}

/// What the next drop of an [`Acts`] does.
type Act = Rc<Cell<Option<Box<dyn Fn()>>>>;

/// Runs its function when it is dropped. Two with the same number are equal.
#[derive(Clone)]
struct Acts(u32, Act);

impl PartialEq for Acts {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Drop for Acts {
    fn drop(&mut self) {
        if let Some(act) = self.1.take() {
            act();
        }
    }
}

type Numbers = Calls<u32, Answer>;

/// A load of `key` whose values run `act` when they are dropped.
fn acting(api: &Numbers, key: ReadSignal<u32>, act: &Act) -> Load<u32, Acts, &'static str> {
    let (function, act) = (api.function(), Rc::clone(act));
    load(
        move || Some(key.get()),
        move |key, cancel| {
            let (answer, act) = (function(key, cancel), Rc::clone(&act));
            async move { answer.await.map(|number| Acts(number, act)) }
        },
    )
}

fn answer_number(clock: &TestClock, api: &Numbers) {
    clock.run_due();
    next(api).answer(Ok(1));
    clock.run_due();
}

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_of_the_key_while_a_request_runs() {
    with_clock(|clock, api: &Numbers| {
        let (dialog, act) = (scope_slot(), Act::default());
        let (messages, select) = dialog
            .enter(|| {
                let (selected, select) = signal(1);
                (acting(api, selected, &act), select)
            })
            .unwrap();
        answer_number(clock, api);
        messages.reload();
        clock.run_due();
        let running = next(api);
        act.set(Some(Box::new(move || dialog.clear())));
        select.set(2);
        assert!(running.cancel.is_cancelled());
        clock.run_due();
        assert!(api.next().is_none(), "the scope is gone");
    });
}

#[test]
fn the_drop_of_an_old_value_can_change_the_key_and_end_the_scope() {
    with_clock(|clock, api: &Numbers| {
        for runs in [true, false] {
            let (dialog, act) = (scope_slot(), Act::default());
            let (selected, select) = signal(1);
            let messages = dialog.enter(|| acting(api, selected, &act)).unwrap();
            answer_number(clock, api);
            if runs {
                messages.reload();
                clock.run_due();
                next(api);
            }
            act.set(Some(Box::new(move || {
                select.set(3);
                dialog.clear();
            })));
            select.set(2);
            clock.run_due();
            assert!(api.next().is_none(), "the scope is gone");
        }
    });
}

#[test]
fn a_key_that_the_drop_of_an_old_value_changes_is_not_lost() {
    with_clock(|clock, api: &Numbers| {
        let act = Act::default();
        let (selected, select) = signal(1);
        acting(api, selected, &act);
        answer_number(clock, api);
        act.set(Some(Box::new(move || select.set(3))));
        select.set(2);
        clock.run_due();
        assert_eq!(next(api).input, 3);
        assert!(api.next().is_none());
    });
}

#[test]
fn a_key_that_the_drop_of_an_old_key_changes_is_not_lost() {
    with_clock(|clock, api: &Numbers| {
        let act = Act::default();
        let (selected, select) = signal(1);
        let (own, function) = (Rc::clone(&act), api.function());
        load(
            move || Some(Acts(selected.get(), Rc::clone(&own))),
            move |key, cancel| function(key.0, cancel),
        );
        answer_number(clock, api);
        act.set(Some(Box::new(move || select.set(3))));
        select.set(2);
        clock.run_due();
        assert_eq!(next(api).input, 3);
        assert!(api.next().is_none());
    });
}

/// A key that closes its dialog when it is compared with number 2.
#[derive(Clone)]
struct ClosesAtTwo(u32, ScopeSlot);

impl PartialEq for ClosesAtTwo {
    fn eq(&self, other: &Self) -> bool {
        if other.0 == 2 {
            self.1.clear();
        }
        self.0 == other.0
    }
}

#[test]
fn the_function_of_the_key_and_the_comparison_of_two_keys_can_end_the_scope() {
    with_clock(|clock, api: &Numbers| {
        for by_function in [true, false] {
            let dialog = scope_slot();
            let (selected, select) = signal(1);
            let function = api.function();
            dialog.enter(|| {
                load(
                    move || {
                        let key = selected.get();
                        if by_function && key == 2 {
                            dialog.clear();
                        }
                        Some(ClosesAtTwo(key, dialog))
                    },
                    move |key, cancel| function(key.0, cancel),
                )
            });
            answer_number(clock, api);
            select.set(2);
            clock.run_due();
            assert!(api.next().is_none(), "the scope is gone");
        }
    });
}

#[test]
fn an_on_cancel_function_that_changes_the_key_during_an_edit_keeps_the_new_one() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("a"));
        let messages = load(move || selected.get(), api.function());
        answer(clock, api, Ok(1));
        messages.reload();
        clock.run_due();
        next(api).cancel.on_cancel(move || select.set(Some("b")));
        messages.edit(|_| panic!("the value of `a` is gone"));
        clock.run_due();
        assert_eq!(state(messages), (None, None, true));
        assert_eq!(next(api).input, "b");
        assert!(api.next().is_none());
    });
}

#[test]
fn a_function_that_changes_its_own_key_loads_only_the_new_one() {
    with_clock(|clock, api| {
        let (selected, select) = signal(Some("old"));
        let function = api.function();
        let messages = load(
            move || selected.get(),
            move |key, cancel| {
                if key == "old" {
                    select.set(Some("new"));
                }
                function(key, cancel)
            },
        );
        clock.run_due();
        let old = next(api);
        assert!(old.cancel.is_cancelled());
        old.answer(Ok(1));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(messages), (Some(2), None, false));
        assert!(api.next().is_none());
    });
}

#[test]
fn a_function_that_ends_its_own_scope_writes_nothing_and_does_not_panic() {
    let clock = TestClock::install();
    let slot = scope(scope_slot).0;
    for ready in [false, true] {
        slot.enter(|| {
            load(
                || Some("a"),
                move |_, cancel: Cancel| {
                    slot.clear();
                    assert!(cancel.is_cancelled());
                    poll_fn(move |_| {
                        if ready {
                            Poll::Ready(Answer::Ok(1))
                        } else {
                            Poll::Pending
                        }
                    })
                },
            )
        });
        clock.run_due();
    }
    assert_eq!(kept(), 0);
}

// The time limit.

#[test]
fn a_load_has_a_time_limit_of_30_seconds() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        let call = next(api);
        clock.advance(secs(30) - millis(1));
        assert_eq!(state(tasks), (None, None, true));
        clock.advance(millis(1));
        assert!(call.cancel.is_cancelled());
        assert_eq!(state(tasks), (None, Some(Failure::TimedOut), false));
    });
}

#[test]
fn the_time_limit_cancels_and_a_reload_then_works() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).time_limit(secs(10));
        answer(clock, api, Ok(1));
        tasks.reload();
        clock.run_due();
        let call = next(api);
        let (aborted, abort) = log();
        call.cancel.on_cancel(move || abort(1));
        clock.advance(secs(10));
        assert_eq!(*aborted.borrow(), [1]);
        assert_eq!(state(tasks), (Some(1), Some(Failure::TimedOut), false));
        call.answer(Ok(9));
        clock.advance(secs(600));
        assert!(api.next().is_none(), "no retry by itself");
        tasks.reload();
        answer(clock, api, Ok(2));
        assert_eq!(state(tasks), (Some(2), None, false));
    });
}

#[test]
fn an_answer_in_the_same_step_as_the_limit_counts() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).time_limit(secs(10));
        clock.run_due();
        let call = next(api);
        clock.advance(secs(9));
        call.answer(Ok(1));
        clock.advance(secs(1));
        assert_eq!(state(tasks), (Some(1), None, false));
    });
}

#[test]
fn a_limit_of_max_is_none_and_keeps_no_timer() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).time_limit(Duration::MAX);
        clock.run_due();
        let call = next(api);
        // The handle and the future.
        assert_eq!(kept(), 2);
        clock.advance(secs(100_000));
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(tasks), (Some(1), None, false));
    });
}

#[test]
fn a_load_whose_future_panicked_is_timed_out_at_its_limit() {
    with_clock(|clock, _: &Api| {
        let broken: Load<(), u32, ()> =
            load(|| Some(()), |(), _| async { panic!("simulated") }).time_limit(secs(5));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert!(broken.running().get());
        clock.advance(secs(5));
        assert_eq!(broken.error().get(), Some(Failure::TimedOut));
        assert!(!broken.running().get());
    });
}

#[test]
fn a_load_whose_function_panicked_is_timed_out_at_its_limit() {
    fn broken((): (), _: Cancel) -> std::future::Ready<Result<u32, ()>> {
        panic!("simulated")
    }
    with_clock(|clock, _: &Api| {
        let tasks = load(|| Some(()), broken).time_limit(secs(5));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        clock.advance(secs(5));
        assert_eq!(tasks.error().get(), Some(Failure::TimedOut));
        assert!(!tasks.running().get());
    });
}

// Edit.

#[test]
fn an_edit_during_a_request_cancels_it_and_starts_again() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        clock.run_due();
        let old = next(api);
        tasks.edit(|value| *value = 6);
        assert!(old.cancel.is_cancelled());
        assert_eq!(state(tasks), (Some(6), None, true));
        old.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(6));
        next(api).answer(Ok(7));
        clock.run_due();
        assert_eq!(state(tasks), (Some(7), None, false));
    });
}

#[test]
fn an_edit_without_a_request_starts_none() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).gather(secs(5));
        answer(clock, api, Ok(1));
        tasks.edit(|value| *value += 1);
        assert_eq!(state(tasks), (Some(2), None, false));
        clock.advance(secs(60));
        assert!(api.next().is_none());
        // A reload that waits is left as it is.
        tasks.reload();
        clock.advance(secs(1));
        tasks.edit(|value| *value += 1);
        assert!(api.next().is_none());
        clock.advance(secs(4));
        next(api);
    });
}

#[test]
fn an_edit_without_a_value_does_nothing() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        clock.run_due();
        let call = next(api);
        tasks.edit(|_| panic!("there is no value"));
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(tasks), (Some(1), None, false));
    });
}

#[test]
fn with_an_edit_before_each_answer_no_answer_replaces_an_edit() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(100));
        tasks.reload();
        clock.run_due();
        for number in 0..10 {
            let call = next(api);
            tasks.edit(move |value| *value = number);
            call.answer(Ok(100));
            clock.run_due();
            assert_eq!(state(tasks), (Some(number), None, true));
        }
    });
}

// Retry.

#[test]
fn retry_waits_as_the_function_says_and_stops_with_none() {
    with_clock(|clock, api| {
        let tries = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&tries);
        let tasks = load(|| Some("tasks"), api.function()).retry(move |error, number| {
            seen.borrow_mut().push((error.clone(), number));
            (number < 3).then(|| secs(u64::from(number)))
        });
        answer(clock, api, Err("offline"));
        assert_eq!(state(tasks), (None, None, true), "no error while it waits");
        clock.advance(millis(999));
        assert!(api.next().is_none());
        clock.advance(millis(1));
        next(api).answer(Err("busy"));
        clock.run_due();
        clock.advance(secs(2) - millis(1));
        assert!(api.next().is_none());
        clock.advance(millis(1));
        next(api).answer(Err("offline"));
        clock.run_due();
        assert_eq!(state(tasks), (None, OFFLINE, false));
        clock.advance(secs(600));
        assert!(api.next().is_none());
        assert_eq!(
            *tries.borrow(),
            [
                (Failure::Failed("offline"), 1),
                (Failure::Failed("busy"), 2),
                (Failure::Failed("offline"), 3),
            ]
        );
    });
}

#[test]
fn retry_counts_again_from_zero_after_an_answer_another_key_and_a_give_up() {
    with_clock(|clock, api| {
        let numbers = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&numbers);
        let (selected, select) = signal(Some("a"));
        let tasks = load(move || selected.get(), api.function()).retry(move |_, number| {
            seen.borrow_mut().push(number);
            (number < 2).then(|| secs(1))
        });
        answer(clock, api, Err("offline"));
        clock.advance(secs(1));
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Err("offline"));
        // Another key ends the wait.
        select.set(Some("b"));
        clock.run_due();
        assert_eq!(next(api).input, "b");
        clock.advance(secs(5));
        assert!(api.next().is_none(), "the wait of `a` is gone");
        select.set(Some("c"));
        answer(clock, api, Err("offline"));
        clock.advance(secs(1));
        answer(clock, api, Err("offline"));
        tasks.reload();
        answer(clock, api, Err("offline"));
        assert_eq!(*numbers.borrow(), [1, 1, 1, 2, 1]);
    });
}

#[test]
fn a_reload_during_the_wait_starts_now_and_counts_again() {
    with_clock(|clock, api| {
        let numbers = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&numbers);
        let tasks = load(|| Some("tasks"), api.function())
            .gather(secs(60))
            .retry(move |_, number| {
                seen.borrow_mut().push(number);
                Some(secs(10))
            });
        answer(clock, api, Err("offline"));
        clock.advance(secs(1));
        tasks.reload();
        clock.run_due();
        next(api).answer(Err("offline"));
        clock.run_due();
        clock.advance(secs(10));
        next(api);
        assert_eq!(*numbers.borrow(), [1, 1]);
    });
}

#[test]
fn a_trigger_during_a_request_that_fails_takes_the_place_of_a_retry() {
    with_clock(|clock, api| {
        let tasks =
            load(|| Some("tasks"), api.function()).retry(|_, _| panic!("a trigger waits already"));
        clock.run_due();
        let first = next(api);
        tasks.reload();
        first.answer(Err("offline"));
        clock.run_due();
        assert_eq!(state(tasks), (None, OFFLINE, true));
        next(api);
    });
}

#[test]
fn a_time_limit_can_be_tried_again_and_each_try_has_its_own() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function())
            .time_limit(secs(5))
            .retry(|error, number| {
                assert_eq!(*error, Failure::TimedOut);
                (number < 2).then(|| secs(1))
            });
        clock.advance(secs(5));
        assert_eq!(state(tasks), (None, None, true));
        next(api);
        clock.advance(secs(1));
        next(api);
        clock.advance(secs(5) - millis(1));
        assert_eq!(state(tasks), (None, None, true));
        clock.advance(millis(1));
        assert_eq!(state(tasks), (None, Some(Failure::TimedOut), false));
    });
}

#[test]
fn an_edit_during_the_wait_leaves_it() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function()).retry(|_, _| Some(secs(5)));
        answer(clock, api, Ok(1));
        tasks.reload();
        answer(clock, api, Err("offline"));
        tasks.edit(|value| *value = 2);
        assert_eq!(state(tasks), (Some(2), None, true));
        clock.advance(secs(5) - millis(1));
        assert!(api.next().is_none());
        clock.advance(millis(1));
        next(api);
    });
}

#[test]
fn a_retry_function_that_ends_the_scope_or_reloads_makes_no_second_request() {
    with_clock(|clock, api| {
        let slot = scope_slot();
        slot.enter(|| {
            load(|| Some("tasks"), api.function()).retry(move |_, _| {
                slot.clear();
                Some(secs(1))
            })
        });
        answer(clock, api, Err("offline"));
        clock.advance(secs(5));
        assert!(api.next().is_none());

        let own = Rc::new(Cell::new(None::<Load<&str, u32, &str>>));
        let inner = Rc::clone(&own);
        let tasks = load(|| Some("tasks"), api.function()).retry(move |_, _| {
            inner.get().unwrap().reload();
            Some(secs(1))
        });
        own.set(Some(tasks));
        answer(clock, api, Err("offline"));
        assert_eq!(state(tasks), (None, OFFLINE, true));
        next(api);
        clock.advance(secs(5));
        assert!(api.next().is_none());
    });
}

// The end of the scope.

#[test]
fn the_end_of_the_scope_runs_on_cancel_drops_the_future_and_writes_nothing() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let held = Rc::new(());
    let (slot, owner) = scope(scope_slot);
    let (kept_there, run) = (Rc::clone(&held), note.clone());
    let (value, running) = scope(|| {
        let shown = slot
            .enter(|| {
                load(
                    || Some("a"),
                    move |_, cancel: Cancel| {
                        let (held, run) = (Rc::clone(&kept_there), run.clone());
                        cancel.on_cancel(move || run(1));
                        async move {
                            std::future::pending::<()>().await;
                            drop(held);
                            Answer::Ok(1)
                        }
                    },
                )
            })
            .unwrap();
        (shown.value(), shown.running())
    })
    .0;
    clock.run_due();
    assert_eq!(Rc::strong_count(&held), 3);
    effect(move || {
        // It runs one time: the signals are not written at the end.
        if value.get().is_some() || !running.get() {
            note(9);
        }
        note(2);
    });
    slot.clear();
    assert_eq!(*seen.borrow(), [2, 1]);
    assert_eq!(Rc::strong_count(&held), 1, "the future and the function");
    assert_eq!(kept(), 0);
    owner.dispose();
}

#[test]
fn a_slot_ends_the_request_of_the_dialog_before() {
    let clock = TestClock::install();
    let api = Api::new();
    let (dialog, owner) = scope(scope_slot);
    // From here on as in an event handler: no scope runs.
    let open = |key| dialog.enter(|| load(move || Some(key), api.function()));
    let first = open("a").unwrap();
    clock.run_due();
    let call = next(&api);
    open("b").unwrap();
    assert!(call.cancel.is_cancelled());
    first.reload();
    first.edit(|_| panic!("`first` is gone"));
    let _ = first.time_limit(secs(1)).gather(secs(1)).retry(|_, _| None);
    clock.run_due();
    assert_eq!(next(&api).input, "b");
    owner.dispose();
    assert!(open("c").is_none(), "the island is gone");
    clock.advance(secs(60));
    assert!(api.next().is_none());
    assert_eq!(kept(), 0);
}

#[test]
fn a_load_that_is_over_keeps_only_its_handle() {
    with_clock(|clock, api| {
        let held = Rc::new(());
        load(|| Some("tasks"), api.function());
        clock.run_due();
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
fn a_load_outside_a_scope_stays() {
    let clock = TestClock::install();
    let api = Api::new();
    let tasks = load(|| Some("tasks"), api.function());
    answer(&clock, &api, Ok(1));
    assert_eq!(state(tasks), (Some(1), None, false));
    assert_eq!(kept(), 1);
}

#[test]
fn a_load_that_a_timer_makes_has_no_owner_and_loads() {
    with_clock(|clock, api| {
        let made = Rc::new(Cell::new(None));
        let (into, function) = (Rc::clone(&made), api.function());
        let function = Rc::new(function);
        timeout(secs(1), move |_| {
            let function = Rc::clone(&function);
            into.set(Some(load(
                || Some("late"),
                move |key, cancel| function(key, cancel),
            )));
        });
        clock.advance(secs(1));
        next(api).answer(Ok(3));
        clock.run_due();
        assert_eq!(state(made.get().unwrap()), (Some(3), None, false));
    });
}

// The cancel signal.

#[test]
fn a_cancel_sets_the_flag_runs_the_functions_in_order_and_drops_the_future() {
    struct OnDrop(Box<dyn Fn()>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    let clock = TestClock::install();
    let (seen, note) = log();
    let slot = scope(scope_slot).0;
    let signal = Rc::new(RefCell::new(None::<Cancel>));
    let (held, dropped) = (Rc::clone(&signal), note.clone());
    slot.enter(|| {
        load(
            || Some("a"),
            move |_, cancel: Cancel| {
                *held.borrow_mut() = Some(cancel);
                let dropped = dropped.clone();
                let guard = OnDrop(Box::new(move || dropped(3)));
                async move {
                    std::future::pending::<()>().await;
                    drop(guard);
                    Answer::Ok(1)
                }
            },
        )
    });
    clock.run_due();
    let cancel = signal.borrow().clone().unwrap();
    let flag = cancel.flag();
    let (first, second, late, seen_flag) = (note.clone(), note.clone(), note.clone(), flag.clone());
    let inside = cancel.clone();
    cancel.on_cancel(move || {
        assert!(inside.is_cancelled() && seen_flag.is_cancelled());
        first(1);
    });
    cancel.on_cancel(move || second(2));
    assert!(!cancel.is_cancelled() && !flag.is_cancelled());
    slot.clear();
    assert_eq!(*seen.borrow(), [1, 2, 3]);
    cancel.on_cancel(move || late(4));
    assert_eq!(*seen.borrow(), [1, 2, 3, 4], "at once after a cancel");
    let other = std::thread::spawn(move || flag.is_cancelled());
    assert!(other.join().unwrap());
}

// Calls.

#[test]
fn a_test_answers_two_loads_in_the_order_it_wants() {
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        let agents = load(|| Some("agents"), api.clone().function());
        clock.run_due();
        let (first, second) = (next(api), next(api));
        assert!(api.next().is_none());
        assert_eq!((first.input, second.input), ("tasks", "agents"));
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!((tasks.value().get(), agents.value().get()), (None, Some(2)));
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(tasks.value().get(), Some(1));
    });
}

#[test]
fn a_call_can_be_answered_before_its_future_waits() {
    let clock = TestClock::install();
    let calls = Calls::<u32, u32>::default();
    let function = calls.function();
    let future = function(7, Cancel::default());
    let call = calls.next().unwrap();
    assert_eq!(call.input, 7);
    call.answer(8);
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert_eq!(future.as_mut().poll(&mut context), Poll::Ready(8));
    drop(clock);
}

#[test]
fn a_handle_can_be_cloned() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    with_clock(|clock, api| {
        let tasks = load(|| Some("tasks"), api.function());
        let copy = cloned(&tasks);
        answer(clock, api, Ok(1));
        assert_eq!(state(copy), (Some(1), None, false));
    });
}

#[test]
fn a_panic_in_an_on_cancel_function_still_ends_the_request() {
    with_clock(|clock, api: &Api| {
        let tasks = load(|| Some("tasks"), api.function());
        let before = kept();
        clock.run_due();
        let call = next(api);
        let (seen, note) = log();
        call.cancel.on_cancel(|| panic!("simulated"));
        call.cancel.on_cancel(move || note(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.advance(secs(30)))).is_err());
        assert_eq!(*seen.borrow(), [1]);
        assert_eq!(state(tasks), (None, Some(Failure::TimedOut), false));
        assert_eq!(
            kept(),
            before - 1,
            "only the handle, no timer and no future"
        );
        tasks.reload();
        answer(clock, api, Ok(1));
        assert_eq!(state(tasks), (Some(1), None, false));
    });
}

#[test]
fn a_panic_in_an_on_cancel_function_does_not_stop_a_change_of_the_key() {
    with_clock(|clock, api: &Api| {
        let (selected, select) = signal(Some("a"));
        let item = load(move || selected.get(), api.function());
        answer(clock, api, Ok(1));
        item.reload();
        clock.run_due();
        let call = next(api);
        call.cancel.on_cancel(|| panic!("simulated"));
        call.cancel.on_cancel(move || select.set(Some("c")));
        assert!(catch_unwind(AssertUnwindSafe(|| select.set(Some("b")))).is_err());
        assert_eq!(state(item), (None, None, true));
        clock.run_due();
        assert_eq!(next(api).input, "c", "also the key that a function set");
        assert!(api.next().is_none());
        select.set(Some("d"));
        clock.run_due();
        assert_eq!(next(api).input, "d", "it still follows the key");
    });
}

#[test]
fn a_panic_in_an_on_cancel_function_does_not_lose_an_edit() {
    with_clock(|clock, api: &Api| {
        let tasks = load(|| Some("tasks"), api.function());
        answer(clock, api, Ok(1));
        tasks.reload();
        clock.run_due();
        next(api).cancel.on_cancel(|| panic!("simulated"));
        let edited = catch_unwind(AssertUnwindSafe(|| tasks.edit(|value| *value = 5)));
        assert!(edited.is_err());
        assert_eq!(state(tasks), (Some(5), None, true));
        answer(clock, api, Ok(6));
        assert_eq!(state(tasks), (Some(6), None, false));
    });
}

#[test]
fn a_panic_in_the_retry_function_gives_up() {
    with_clock(|clock, api: &Api| {
        let tasks = load(|| Some("tasks"), api.function()).retry(|_, _| panic!("simulated"));
        clock.run_due();
        next(api).answer(Err("offline"));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(state(tasks), (None, OFFLINE, false));
    });
}
