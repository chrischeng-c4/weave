//! `write_each` with the test clock (ADR 0028, decisions 22 to 33).

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use weave_async::testing::{Calls, TestClock, kept};
use weave_async::{Failure, WriteEach, timeout, write_each};
use weave_reactive::{ScopeSlot, effect, memo, scope, scope_slot};

use crate::{Answer, log, next, secs, with_clock};

/// What to do with which task.
type Decision = (&'static str, &'static str);
type Api = Calls<Decision, Answer>;
type Decide = WriteEach<&'static str, Decision, u32, &'static str>;
type Told = Rc<RefCell<Vec<(Decision, Result<u32, Failure<&'static str>>)>>>;

const T1: Decision = ("t1", "approve");
const T2: Decision = ("t2", "reject");

fn task((task, _): &Decision) -> &'static str {
    task
}

fn telling(decide: Decide) -> Told {
    let told = Told::default();
    let tell = Rc::clone(&told);
    decide.on_done(move |input, result| tell.borrow_mut().push((*input, result.clone())));
    told
}

#[test]
fn two_keys_run_together_and_one_key_once_at_a_time() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        let told = telling(decide);
        assert!(decide.run(T1));
        assert!(decide.run(T2), "another key does not wait");
        assert!(!decide.run(T1), "a double click");
        assert!(!decide.run(("t1", "cancel")), "the same task");
        assert_eq!(decide.running(&"t1"), Some(T1));
        assert_eq!(decide.running(&"t2"), Some(T2));
        assert_eq!(decide.running(&"t3"), None);

        let (first, second) = (next(api), next(api));
        assert!(api.next().is_none());
        second.answer(Err("conflict"));
        clock.run_due();
        assert_eq!(decide.running(&"t2"), None);
        assert_eq!(decide.running(&"t1"), Some(T1));
        assert!(decide.run(("t2", "approve")), "this key is free");
        next(api).answer(Ok(2));
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(
            *told.borrow(),
            [
                (T2, Err(Failure::Failed("conflict"))),
                (("t2", "approve"), Ok(2)),
                (T1, Ok(1)),
            ],
            "the input says which one"
        );
    });
}

#[test]
fn a_key_is_sent_once_for_each_run_also_after_a_time_limit_and_an_error() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        let told = telling(decide);
        decide.run(T1);
        let call = next(api);
        clock.advance(secs(1));
        decide.run(T2);
        next(api).answer(Err("offline"));
        clock.advance(secs(59) - Duration::from_nanos(1));
        assert_eq!(decide.running(&"t1"), Some(T1));
        clock.advance(Duration::from_nanos(1));
        assert!(call.cancel.is_cancelled());
        assert_eq!(decide.running(&"t1"), None);
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "never sent again by itself");
        assert_eq!(
            *told.borrow(),
            [
                (T2, Err(Failure::Failed("offline"))),
                (T1, Err(Failure::TimedOut)),
            ],
            "once for each result"
        );
        assert!(decide.run(T1));
    });
}

#[test]
fn the_app_can_set_another_time_limit() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function()).time_limit(secs(5));
        decide.run(T1);
        clock.advance(secs(4));
        assert!(decide.running(&"t1").is_some());
        clock.advance(secs(1));
        assert!(decide.running(&"t1").is_none());
    });
}

#[test]
fn an_answer_in_the_same_step_as_the_limit_counts() {
    with_clock(|clock, api: &Api| {
        let calls = api.clone();
        timeout(secs(60), move |_| next(&calls).answer(Ok(1)));
        let decide = write_each(task, api.function());
        let told = telling(decide);
        decide.run(T1);
        clock.advance(secs(60));
        assert_eq!(*told.borrow(), [(T1, Ok(1))]);
    });
}

#[test]
fn a_reader_of_one_key_follows_it_and_a_memo_stops_the_other_keys() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (states, (memos, note)) = (Rc::clone(&seen), log());
        effect(move || {
            let action = decide.running(&"t1").map(|(_, action)| action);
            states.borrow_mut().push(action);
        });
        let busy = memo(move || decide.running(&"t1").is_some());
        effect(move || note(u32::from(busy.get())));
        decide.run(T1);
        assert_eq!(*seen.borrow(), [None, Some("approve")]);
        decide.run(T2);
        let (first, second) = (next(api), next(api));
        second.answer(Ok(2));
        clock.run_due();
        first.answer(Ok(1));
        clock.run_due();
        assert_eq!(seen.borrow().last(), Some(&None));
        assert_eq!(*memos.borrow(), [0, 1, 0]);
    });
}

#[test]
fn the_end_of_the_scope_does_not_cancel_and_tells_nobody() {
    let clock = TestClock::install();
    let api = Api::new();
    let (decide, owner) =
        scope(|| write_each(task, api.function()).on_done(|_, _| panic!("the island is gone")));
    decide.run(T1);
    decide.run(T2);
    let (first, second) = (next(&api), next(&api));
    owner.dispose();
    decide.cancel(&"t1");
    assert!(!first.cancel.is_cancelled(), "`cancel` does nothing now");
    assert!(!decide.run(("t3", "approve")));
    first.answer(Ok(1));
    clock.run_due();
    clock.advance(secs(60));
    assert!(second.cancel.is_cancelled(), "it still has its time limit");
    assert_eq!(kept(), 0);
}

#[test]
fn on_done_can_end_its_own_slot_while_another_key_runs() {
    with_clock(|clock, api: &Api| {
        let screen = scope_slot();
        let (seen, note) = log();
        let decide = screen
            .enter(|| {
                write_each(task, api.function()).on_done(move |_, result| {
                    note(*result.as_ref().unwrap());
                    screen.clear();
                })
            })
            .unwrap();
        decide.run(T1);
        decide.run(T2);
        next(api).answer(Ok(1));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(*seen.borrow(), [1]);
    });
}

#[test]
fn a_cancel_stops_only_its_key() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        let told = telling(decide);
        decide.run(T1);
        decide.run(T2);
        let (first, second) = (next(api), next(api));
        decide.cancel(&"t1");
        decide.cancel(&"t3");
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());
        assert_eq!(decide.running(&"t1"), None);
        assert_eq!(decide.running(&"t2"), Some(T2));
        first.answer(Ok(1));
        clock.run_due();
        assert!(told.borrow().is_empty());

        assert!(decide.run(("t1", "again")));
        assert_eq!(next(api).input, ("t1", "again"));
        second.answer(Ok(2));
        clock.run_due();
        assert_eq!(*told.borrow(), [(T2, Ok(2))]);
        decide.cancel(&"t1");
        clock.advance(secs(3600));
        assert_eq!(told.borrow().len(), 1);
        assert!(api.next().is_none());
    });
}

#[test]
fn a_function_of_on_cancel_runs_other_keys_but_not_its_own() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        for by_limit in [false, true] {
            decide.run(T1);
            next(api).cancel.on_cancel(move || {
                assert!(!decide.run(T1), "the last one is not over");
                assert!(decide.run(T2));
            });
            if by_limit {
                clock.advance(secs(60));
            } else {
                decide.cancel(&"t1");
            }
            assert_eq!(decide.running(&"t1"), None);
            assert_eq!(decide.running(&"t2"), Some(T2));
            assert_eq!(next(api).input, T2);
            assert!(api.next().is_none());
            decide.cancel(&"t2");
        }
    });
}

#[test]
fn a_panic_in_the_function_or_the_key_leaves_the_key_usable() {
    with_clock(|clock, api: &Api| {
        let send = api.function();
        let decide = write_each(
            |input: &Decision| {
                assert_ne!(input.0, "bad", "simulated");
                input.0
            },
            move |input: Decision, cancel| {
                assert_ne!(input.1, "bad", "simulated");
                send(input, cancel)
            },
        );
        for bad in [("t1", "bad"), ("bad", "approve")] {
            assert!(catch_unwind(AssertUnwindSafe(|| decide.run(bad))).is_err());
        }
        assert!(decide.running(&"t1").is_none());
        assert!(decide.run(T1));
        next(api).answer(Ok(1));
        clock.run_due();
        assert!(decide.running(&"t1").is_none());
    });
}

#[test]
fn a_key_whose_future_panicked_is_timed_out_at_its_limit() {
    with_clock(|clock, _: &Api| {
        let decide: Decide = write_each(task, |_, _| async { panic!("simulated") });
        let told = telling(decide);
        decide.run(T1);
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(decide.running(&"t1"), Some(T1));
        clock.advance(secs(60));
        assert_eq!(*told.borrow(), [(T1, Err(Failure::TimedOut))]);
        assert_eq!(decide.running(&"t1"), None);
    });
}

#[test]
fn a_panic_in_on_done_does_not_lose_another_answer_of_the_same_step() {
    with_clock(|clock, api: &Api| {
        let (seen, note) = log();
        let decide = write_each(task, api.function()).on_done(move |(task, _), result| {
            assert_ne!(*task, "t1", "simulated");
            note(*result.as_ref().unwrap());
        });
        decide.run(T1);
        decide.run(T2);
        next(api).answer(Ok(1));
        next(api).answer(Ok(2));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        clock.run_due();
        assert_eq!(*seen.borrow(), [2], "its own result, not a time limit");
        assert!(decide.running(&"t1").is_none());
        assert!(decide.running(&"t2").is_none());
        assert!(decide.run(T1));
    });
}

#[test]
fn a_run_of_its_key_from_its_own_function_gives_false_and_from_on_done_it_works() {
    with_clock(|clock, api: &Api| {
        let own = Rc::new(Cell::new(None::<Decide>));
        let (inner, again) = (Rc::clone(&own), Rc::clone(&own));
        let send = api.function();
        let decide = write_each(task, move |input: Decision, cancel| {
            assert!(!inner.get().unwrap().run(input), "it runs already");
            send(input, cancel)
        })
        .on_done(move |input, result| {
            if result.is_err() {
                assert!(again.get().unwrap().run((input.0, "again")));
            }
        });
        own.set(Some(decide));
        decide.run(T1);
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
fn a_function_can_cancel_its_own_key() {
    with_clock(|clock, api: &Api| {
        let own = Rc::new(Cell::new(None::<Decide>));
        let inner = Rc::clone(&own);
        let send = api.function();
        let decide = write_each(task, move |input: Decision, cancel| {
            inner.get().unwrap().cancel(&input.0);
            send(input, cancel)
        });
        let told = telling(decide);
        own.set(Some(decide));
        assert!(decide.run(T1));
        assert_eq!(decide.running(&"t1"), None);
        next(api).answer(Ok(1));
        clock.advance(secs(60));
        assert!(told.borrow().is_empty());
        own.set(None);
    });
}

#[test]
fn a_function_that_ends_its_own_scope_is_sent_and_tells_nobody() {
    with_clock(|clock, api: &Api| {
        let screen = scope_slot();
        let send = api.function();
        let decide = screen
            .enter(|| {
                write_each(task, move |input, cancel| {
                    screen.clear();
                    send(input, cancel)
                })
                .on_done(|_, _| panic!("the screen is gone"))
            })
            .unwrap();
        assert!(decide.run(T1), "it is on its way");
        next(api).answer(Ok(1));
        clock.run_due();
    });
}

#[test]
#[allow(clippy::clone_on_copy)]
fn a_handle_can_be_cloned() {
    with_clock(|_, api: &Api| {
        let decide = write_each(task, api.function());
        assert!(decide.clone().run(T1));
        assert!(!decide.run(T1));
    });
}

#[test]
fn a_reader_hears_of_the_end_although_on_done_panicked() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function()).on_done(|_, _| panic!("simulated"));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || states.borrow_mut().push(decide.running(&"t1").is_some()));
        decide.run(T1);
        next(api).answer(Ok(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(*seen.borrow(), [false, true, false]);
    });
}

#[test]
fn a_panic_in_a_function_of_on_cancel_still_ends_the_key() {
    with_clock(|clock, api: &Api| {
        let decide = write_each(task, api.function());
        let told = telling(decide);
        let before = kept();
        for by_limit in [false, true] {
            decide.run(T1);
            next(api).cancel.on_cancel(|| panic!("simulated"));
            let ended = catch_unwind(AssertUnwindSafe(|| {
                if by_limit {
                    clock.advance(secs(60));
                } else {
                    decide.cancel(&"t1");
                }
            }));
            assert!(ended.is_err());
            assert_eq!(kept(), before);
            assert_eq!(decide.running(&"t1"), None);
        }
        assert_eq!(*told.borrow(), [(T1, Err(Failure::TimedOut))]);
    });
}

#[test]
fn a_key_that_its_own_function_cancels_wakes_no_reader() {
    with_clock(|_, api: &Api| {
        let own = Rc::new(Cell::new(None::<Decide>));
        let inner = Rc::clone(&own);
        let send = api.function();
        let decide = write_each(task, move |input: Decision, cancel| {
            inner.get().unwrap().cancel(&input.0);
            send(input, cancel)
        });
        own.set(Some(decide));
        let (runs, note) = log();
        effect(move || note(u32::from(decide.running(&"t1").is_some())));
        decide.run(T1);
        assert_eq!(*runs.borrow(), [0]);
        own.set(None);
    });
}

/// An input that runs a function when it is dropped.
#[derive(Clone)]
struct OnDrop(Rc<dyn Fn()>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        (self.0)();
    }
}

#[test]
fn the_drop_of_an_input_can_read_the_write() {
    with_clock(|clock, _: &Api| {
        type Slow = WriteEach<(), OnDrop, (), ()>;
        let own = Rc::new(Cell::new(None::<Slow>));
        let inner = Rc::clone(&own);
        let (seen, note) = log();
        let input = OnDrop(Rc::new(move || {
            // Only while no clone of the input is made for the answer.
            if let Some(decide) = inner.take() {
                note(u32::from(decide.running(&()).is_some()));
            }
        }));
        let decide: Slow = write_each(|_: &OnDrop| (), |_, _| async { Ok(()) });
        decide.run(input.clone());
        own.set(Some(decide));
        decide.cancel(&());
        clock.run_due();
        assert_eq!(*seen.borrow(), [0]);
        own.set(None);
        drop(input);
    });
}

/// Ends the scope of its write when it is dropped, after `armed` is set.
#[derive(Clone)]
struct Ends {
    armed: Rc<Cell<bool>>,
    dialog: ScopeSlot,
}

impl Drop for Ends {
    fn drop(&mut self) {
        if self.armed.get() {
            self.dialog.clear();
        }
    }
}

#[test]
fn the_drop_of_an_input_can_end_the_scope() {
    with_clock(|clock, api: &Calls<Ends, Answer>| {
        for answer in [true, false] {
            let (armed, dialog) = (Rc::new(Cell::new(false)), scope_slot());
            let decide = dialog
                .enter(|| write_each(|_: &Ends| 1, api.function()))
                .unwrap();
            decide.run(Ends {
                armed: Rc::clone(&armed),
                dialog,
            });
            let call = next(api);
            if answer {
                call.answer(Ok(1));
                armed.set(true);
                clock.run_due();
            } else {
                armed.set(true);
                decide.cancel(&1);
            }
            assert!(!decide.run(Ends { armed, dialog }), "the scope is gone");
        }
    });
}
