//! `write` with the test clock (ADR 0028, decisions 21 to 33).

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use weave_async::testing::{Calls, TestClock, kept};
use weave_async::{Cancel, Failure, Write, load, timeout, write};
use weave_reactive::{ScopeSlot, effect, on_cleanup, scope, scope_slot, signal};

use crate::{Answer, log, next, secs, with_clock};

type Api = Calls<&'static str, Answer>;
type Save = Write<&'static str, u32, &'static str>;
type State = (Option<u32>, Option<Failure<&'static str>>, bool);

fn state(write: Save) -> State {
    (
        write.value().get_untracked(),
        write.error().get_untracked(),
        write.running().get_untracked(),
    )
}

const EMPTY: State = (None, None, false);
const RUNNING: State = (None, None, true);

/// The results that `on_done` got.
type Told = Rc<RefCell<Vec<(&'static str, Result<u32, Failure<&'static str>>)>>>;

fn telling(save: Save) -> Told {
    let told = Told::default();
    let tell = Rc::clone(&told);
    save.on_done(move |input, result| tell.borrow_mut().push((*input, result.clone())));
    told
}

#[test]
fn a_run_sends_at_once_and_the_answer_is_the_value() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let told = telling(save);
        assert_eq!(state(save), EMPTY);
        assert!(save.run("one"));
        assert_eq!(state(save), RUNNING);
        let call = next(api);
        assert_eq!(call.input, "one");
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
        assert_eq!(*told.borrow(), [("one", Ok(1))]);
    });
}

#[test]
fn a_run_clears_the_last_value_and_error() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        for (answer, after) in [
            (Err("full"), (None, Some(Failure::Failed("full")), false)),
            (Ok(1), (Some(1), None, false)),
            (Ok(2), (Some(2), None, false)),
        ] {
            assert!(save.run("save"));
            assert_eq!(state(save), RUNNING);
            next(api).answer(answer);
            clock.run_due();
            assert_eq!(state(save), after);
        }
    });
}

#[test]
fn a_write_is_sent_once_for_each_run_also_after_a_time_limit_and_an_error() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let told = telling(save);
        assert!(save.run("one"));
        assert!(!save.run("two"), "a double click");
        let call = next(api);
        assert!(api.next().is_none());
        clock.advance(secs(3600));
        assert!(call.cancel.is_cancelled());
        assert_eq!(state(save), (None, Some(Failure::TimedOut), false));
        assert!(api.next().is_none(), "never sent again by itself");

        assert!(save.run("three"));
        next(api).answer(Err("offline"));
        clock.advance(secs(3600));
        assert!(api.next().is_none(), "nor after an error");
        assert_eq!(
            *told.borrow(),
            [
                ("one", Err(Failure::TimedOut)),
                ("three", Err(Failure::Failed("offline"))),
            ],
            "once for each result"
        );
        // An answer after the time limit is for nobody.
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(told.borrow().len(), 2);
        assert_eq!(state(save), (None, Some(Failure::Failed("offline")), false));
    });
}

#[test]
fn a_write_has_a_time_limit_of_60_seconds_and_the_app_can_set_another() {
    with_clock(|clock, api: &Api| {
        let usual = write(api.function());
        let short = write(api.function()).time_limit(secs(5));
        let never = write(api.function()).time_limit(Duration::MAX);
        for save in [usual, short, never] {
            save.run("save");
        }
        clock.advance(secs(5) - Duration::from_nanos(1));
        assert!(short.running().get());
        clock.advance(Duration::from_nanos(1));
        assert_eq!(state(short), (None, Some(Failure::TimedOut), false));
        clock.advance(secs(55) - Duration::from_nanos(1));
        assert!(usual.running().get());
        clock.advance(Duration::from_nanos(1));
        assert_eq!(state(usual), (None, Some(Failure::TimedOut), false));
        clock.advance(secs(1_000_000));
        assert_eq!(state(never), RUNNING);
    });
}

#[test]
fn an_answer_in_the_same_step_as_the_limit_counts() {
    with_clock(|clock, api: &Api| {
        let calls = api.clone();
        timeout(secs(60), move |_| next(&calls).answer(Ok(1)));
        let save = write(api.function());
        let told = telling(save);
        save.run("save");
        clock.advance(secs(60));
        assert_eq!(state(save), (Some(1), None, false));
        assert_eq!(told.borrow().len(), 1);
    });
}

#[test]
fn a_reader_sees_the_start_and_the_result_as_one_change_each() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || {
            let state = (save.value().get(), save.error().get(), save.running().get());
            states.borrow_mut().push(state);
        });
        save.run("one");
        next(api).answer(Err("full"));
        clock.run_due();
        save.run("two");
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(
            *seen.borrow(),
            [
                EMPTY,
                RUNNING,
                (None, Some(Failure::Failed("full")), false),
                RUNNING,
                (Some(2), None, false),
            ]
        );
    });
}

#[test]
fn a_write_can_close_its_own_dialog_and_update_the_list() {
    with_clock(|clock, api: &Api| {
        let list = load(|| Some("list"), api.function());
        clock.run_due();
        next(api).answer(Ok(1));
        clock.run_due();
        let dialog = scope_slot();
        let save = dialog
            .enter(|| {
                write(api.function()).on_done(move |_, result| {
                    if let Ok(value) = result {
                        list.edit(|old| *old = *value);
                        list.reload();
                        dialog.clear();
                    }
                })
            })
            .unwrap();
        save.run("save");
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(list.value().get(), Some(2));
        assert_eq!(next(api).input, "list");
        assert!(!save.run("late"), "the dialog is gone");
        assert!(api.next().is_none());
    });
}

#[test]
fn a_write_goes_on_when_its_dialog_closes_and_tells_nobody() {
    with_clock(|clock, api: &Api| {
        for result in [Some(Ok(1)), Some(Err("full")), None] {
            let dialog = scope_slot();
            let before = kept();
            let save = dialog
                .enter(|| write(api.function()).on_done(|_, _| panic!("the dialog is gone")))
                .unwrap();
            save.run("one");
            let call = next(api);
            dialog.clear();
            save.cancel();
            assert!(!call.cancel.is_cancelled(), "`cancel` does nothing now");
            let cancel = call.cancel.clone();
            if let Some(result) = result {
                call.answer(result);
                clock.run_due();
                assert!(!cancel.is_cancelled());
            } else {
                clock.advance(secs(60));
                assert!(cancel.is_cancelled(), "it still has its time limit");
            }
            assert_eq!(kept(), before, "nothing is left");
        }
    });
}

#[test]
fn the_end_of_the_scope_frees_on_done_and_the_answer_frees_the_rest() {
    let clock = TestClock::install();
    let api = Api::new();
    let (held, sends) = (Rc::new(()), Rc::new(()));
    let (tell, send) = (Rc::clone(&held), Rc::clone(&sends));
    let function = api.function();
    let (save, owner) = scope(|| {
        write(move |input, cancel| {
            let _send = &send;
            function(input, cancel)
        })
        .on_done(move |_, _| drop(Rc::clone(&tell)))
    });
    save.run("one");
    owner.dispose();
    assert_eq!(Rc::strong_count(&held), 1);
    next(&api).answer(Ok(1));
    clock.run_due();
    assert_eq!(Rc::strong_count(&sends), 1);
    assert_eq!(kept(), 0);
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
fn a_cancel_stops_the_call_and_a_run_works_again() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let told = telling(save);
        let before = kept();
        save.run("one");
        let call = next(api);
        let (seen, note) = log();
        call.cancel.on_cancel(move || note(1));
        save.cancel();
        assert!(call.cancel.is_cancelled());
        assert_eq!(*seen.borrow(), [1]);
        assert_eq!(state(save), EMPTY);
        assert_eq!(kept(), before, "neither the future nor the limit");
        call.answer(Ok(1));
        clock.advance(secs(3600));
        assert_eq!(state(save), EMPTY);
        assert!(told.borrow().is_empty());

        assert!(save.run("two"));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(save), (Some(2), None, false));
        save.cancel();
        assert_eq!(state(save), (Some(2), None, false), "nothing runs");
        assert_eq!(*told.borrow(), [("two", Ok(2))]);
    });
}

#[test]
fn a_cancel_drops_an_answer_that_was_not_delivered_yet() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let told = telling(save);
        save.run("one");
        next(api).answer(Ok(1));
        save.cancel();
        clock.run_due();
        assert_eq!(state(save), EMPTY);
        assert!(told.borrow().is_empty());
    });
}

#[test]
fn a_function_of_on_cancel_cannot_run_the_write_and_can_end_its_scope() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let told = telling(save);
        let (seen, note) = log();
        for by_limit in [false, true] {
            save.run("one");
            let note = note.clone();
            next(api).cancel.on_cancel(move || {
                note(u32::from(save.run("no")));
                save.cancel();
            });
            if by_limit {
                clock.advance(secs(60));
            } else {
                save.cancel();
            }
            assert!(api.next().is_none());
        }
        assert_eq!(*seen.borrow(), [0, 0], "the last one is not over");
        assert_eq!(*told.borrow(), [("one", Err(Failure::TimedOut))]);
        assert_eq!(state(save), (None, Some(Failure::TimedOut), false));

        for by_limit in [false, true] {
            let dialog = scope_slot();
            let save = dialog
                .enter(|| write(api.function()).on_done(|_, _| panic!("the dialog is gone")))
                .unwrap();
            save.run("one");
            next(api).cancel.on_cancel(move || dialog.clear());
            if by_limit {
                clock.advance(secs(60));
            } else {
                save.cancel();
            }
            assert!(!save.run("late"));
        }
    });
}

#[test]
fn a_panic_in_a_function_of_on_cancel_leaves_the_write_usable() {
    with_clock(|clock, api: &Api| {
        let send = api.function();
        let went_on = Rc::new(Cell::new(false));
        let after = Rc::clone(&went_on);
        let save = write(move |input, cancel| {
            let (answer, after) = (send(input, cancel), Rc::clone(&after));
            async move {
                let answer = answer.await;
                after.set(true);
                answer
            }
        });
        let told = telling(save);
        let before = kept();
        let (seen, note) = log();
        for by_limit in [false, true] {
            save.run("one");
            clock.run_due();
            let (call, note) = (next(api), note.clone());
            call.cancel.on_cancel(|| panic!("simulated"));
            call.cancel.on_cancel(move || note(1));
            let ended = catch_unwind(AssertUnwindSafe(|| {
                if by_limit {
                    clock.advance(secs(60));
                } else {
                    save.cancel();
                }
            }));
            assert!(ended.is_err());
            assert_eq!(kept(), before, "the future is dropped");
            call.answer(Ok(1));
            clock.run_due();
            assert!(!went_on.get(), "no code after the `await` runs");
            let error = by_limit.then_some(Failure::TimedOut);
            assert_eq!(state(save), (None, error, false));
        }
        assert_eq!(*seen.borrow(), [1, 1], "the other function ran too");
        assert_eq!(*told.borrow(), [("one", Err(Failure::TimedOut))]);
        assert!(save.run("two"));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(state(save), (Some(2), None, false));
    });
}

#[test]
fn a_panic_in_the_function_leaves_the_write_usable() {
    with_clock(|clock, api: &Api| {
        let send = api.function();
        let save = write(move |input, cancel| {
            assert_ne!(input, "bad", "simulated");
            send(input, cancel)
        });
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        let before = kept();
        assert!(catch_unwind(AssertUnwindSafe(|| save.run("bad"))).is_err());
        assert_eq!(state(save), (Some(1), None, false), "nothing was sent");
        assert_eq!(kept(), before);
        assert!(save.run("good"));
        assert_eq!(next(api).input, "good");
    });
}

#[test]
fn a_write_whose_future_panicked_is_timed_out_at_its_limit() {
    with_clock(|clock, _: &Api| {
        let save: Save = write(|_, _| async { panic!("simulated") });
        let told = telling(save);
        save.run("one");
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(state(save), RUNNING);
        clock.advance(secs(60));
        assert_eq!(state(save), (None, Some(Failure::TimedOut), false));
        assert_eq!(*told.borrow(), [("one", Err(Failure::TimedOut))]);
    });
}

#[test]
fn a_panic_in_on_done_leaves_the_write_usable() {
    with_clock(|clock, api: &Api| {
        let (seen, note) = log();
        let save = write(api.function()).on_done(move |input, result| {
            assert_ne!(*input, "bad", "simulated");
            note(*result.as_ref().unwrap());
        });
        save.run("bad");
        next(api).answer(Ok(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(state(save), (Some(1), None, false), "the result counts");
        assert!(save.run("good"));
        next(api).answer(Ok(2));
        clock.run_due();
        assert_eq!(*seen.borrow(), [2]);
    });
}

#[test]
fn a_second_on_done_takes_the_place_of_the_first() {
    with_clock(|clock, api: &Api| {
        let (seen, note) = log();
        let save = write(api.function())
            .on_done(|_, _| panic!("it was replaced"))
            .on_done(move |_, _| note(2));
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(*seen.borrow(), [2]);
    });
}

/// A write that its own functions can reach.
type Own = Rc<Cell<Option<Save>>>;

#[test]
fn a_run_from_its_own_function_gives_false_and_from_on_done_it_works() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let (inner, again) = (Rc::clone(&own), Rc::clone(&own));
        let send = api.function();
        let save = write(move |input, cancel| {
            assert!(!inner.get().unwrap().run("no"), "it runs already");
            send(input, cancel)
        })
        .on_done(move |_, result| {
            if result.is_err() {
                assert!(again.get().unwrap().run("again"));
            }
        });
        own.set(Some(save));
        save.run("one");
        next(api).answer(Err("offline"));
        clock.run_due();
        assert_eq!(state(save), RUNNING, "the state is that of the new run");
        assert_eq!(next(api).input, "again");
        assert!(api.next().is_none());
        save.cancel();
        own.set(None);
    });
}

#[test]
fn a_run_from_on_done_that_is_over_already_keeps_its_own_state() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let again = Rc::clone(&own);
        let save = write(api.function()).on_done(move |_, _| {
            let save = again.get().unwrap();
            save.run("again");
            save.cancel();
        });
        own.set(Some(save));
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), EMPTY, "not the value of the older run");
        own.set(None);
    });
}

#[test]
fn a_function_can_cancel_its_own_run_and_start_another() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let inner = Rc::clone(&own);
        let send = api.function();
        let polled = Rc::new(Cell::new(0));
        let count = Rc::clone(&polled);
        let (seen, note) = log();
        let save = write(move |input, cancel: Cancel| {
            let save = inner.get().unwrap();
            if input != "again" {
                let note = note.clone();
                cancel.on_cancel(move || note(1));
                save.cancel();
                assert!(cancel.is_cancelled());
            }
            if input == "restart" {
                assert!(save.run("again"));
            }
            let (answer, count) = (send(input, cancel), Rc::clone(&count));
            async move {
                count.set(count.get() + 1);
                answer.await
            }
        });
        let told = telling(save);
        own.set(Some(save));

        save.run("again");
        next(api).answer(Ok(7));
        clock.run_due();
        assert_eq!(state(save), (Some(7), None, false));

        save.run("first");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), EMPTY, "not the value of the run before");
        assert_eq!((polled.get(), seen.borrow().len()), (1, 1));

        assert!(save.run("restart"), "it was called");
        assert_eq!(state(save), RUNNING);
        let (again, dropped) = (next(api), next(api));
        assert_eq!((again.input, dropped.input), ("again", "restart"));
        dropped.answer(Ok(1));
        again.answer(Ok(2));
        clock.run_due();
        assert_eq!(state(save), (Some(2), None, false));
        assert_eq!(*told.borrow(), [("again", Ok(7)), ("again", Ok(2))]);
        assert_eq!(polled.get(), 2);
        own.set(None);
    });
}

#[test]
fn a_function_that_ends_its_own_scope_is_sent_and_tells_nobody() {
    with_clock(|clock, api: &Api| {
        let dialog = scope_slot();
        let send = api.function();
        let save = dialog
            .enter(|| {
                write(move |input, cancel| {
                    dialog.clear();
                    send(input, cancel)
                })
                .on_done(|_, _| panic!("the dialog is gone"))
            })
            .unwrap();
        let before = kept();
        assert!(save.run("one"), "it is on its way");
        assert!(!save.run("two"));
        let call = next(api);
        assert!(!call.cancel.is_cancelled());
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(kept(), before - 1, "the handle is gone too");
    });
}

#[test]
fn a_run_has_no_owner_and_no_reader() {
    with_clock(|clock, api: &Api| {
        let (source, set_source) = signal(0u32);
        let (go, set_go) = signal(false);
        let ((runs, count), (seen, note)) = (log(), log());
        let send = api.function();
        let save = write(move |input, cancel| {
            source.get();
            let (cleanup, timer) = (note.clone(), note.clone());
            on_cleanup(move || cleanup(1));
            timeout(secs(1), move |_| timer(2));
            send(input, cancel)
        });
        effect(move || {
            count(0);
            if go.get() {
                save.run("one");
            }
        });
        set_go.set(true);
        set_source.set(1);
        assert_eq!(runs.borrow().len(), 2, "the effect does not read `source`");
        set_go.set(false);
        assert_eq!(runs.borrow().len(), 3);
        clock.advance(secs(1));
        assert_eq!(*seen.borrow(), [2], "the effect does not own the timer");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(save.value().get(), Some(1));
    });
}

#[test]
fn a_write_outside_a_scope_stays() {
    let clock = TestClock::install();
    let api = Api::new();
    let save = write(api.function());
    save.run("one");
    next(&api).answer(Ok(1));
    clock.run_due();
    assert_eq!(state(save), (Some(1), None, false));
    assert!(save.run("two"));
}

#[test]
#[allow(clippy::clone_on_copy)]
fn a_handle_can_be_cloned() {
    with_clock(|_, api: &Api| {
        let save = write(api.function());
        assert!(save.clone().run("one"));
        assert!(!save.run("two"));
    });
}

/// Counts the runs of an effect that calls `read`.
fn reads(read: impl Fn() + 'static) -> Rc<Cell<u32>> {
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    effect(move || {
        read();
        count.set(count.get() + 1);
    });
    runs
}

#[test]
fn a_reader_hears_of_the_result_although_on_done_panicked() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function()).on_done(|_, _| panic!("simulated"));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let states = Rc::clone(&seen);
        effect(move || {
            let state = (save.value().get(), save.error().get(), save.running().get());
            states.borrow_mut().push(state);
        });
        save.run("one");
        next(api).answer(Ok(1));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(*seen.borrow(), [EMPTY, RUNNING, (Some(1), None, false)]);
        clock.run_due();
    });
}

#[test]
fn a_run_from_on_done_whose_function_panics_does_not_hide_the_result() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let again = Rc::clone(&own);
        let send = api.function();
        let save = write(move |input, cancel| {
            assert_ne!(input, "bad", "simulated");
            send(input, cancel)
        })
        .on_done(move |_, _| {
            again.get().unwrap().run("bad");
        });
        own.set(Some(save));
        save.run("one");
        next(api).answer(Err("full"));
        assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
        assert_eq!(state(save), (None, Some(Failure::Failed("full")), false));
        own.set(None);
    });
}

#[test]
fn a_run_that_its_own_function_cancels_clears_the_error_and_a_reader_runs_only_for_a_change() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let inner = Rc::clone(&own);
        let send = api.function();
        let save = write(move |input, cancel| {
            if input == "cancel" {
                inner.get().unwrap().cancel();
            }
            send(input, cancel)
        });
        own.set(Some(save));
        let values = reads(move || save.value().with(|_| ()));
        let running = reads(move || save.running().with(|_| ()));
        save.run("one");
        next(api).answer(Err("full"));
        clock.run_due();
        assert_eq!((values.get(), running.get()), (1, 3), "no value yet");
        save.run("cancel");
        assert_eq!(state(save), EMPTY);
        assert_eq!((values.get(), running.get()), (1, 3), "nothing changed");
        own.set(None);
    });
}

/// Runs a function when it is dropped, as a value of an app can.
struct OnDrop(Rc<dyn Fn()>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        (self.0)();
    }
}

#[test]
fn the_drop_of_a_value_or_an_error_can_read_the_write() {
    with_clock(|clock, _: &Api| {
        type Slow = Write<bool, OnDrop, OnDrop>;
        let own = Rc::new(Cell::new(None::<Slow>));
        let inner = Rc::clone(&own);
        let (seen, note) = log();
        let read: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(save) = inner.get() {
                let value = save.value().with_untracked(Option::is_some);
                let error = save.error().with_untracked(Option::is_some);
                note(u32::from(value || error));
            }
        });
        let save: Slow = write(move |good, _| {
            let value = OnDrop(Rc::clone(&read));
            async move { if good { Ok(value) } else { Err(value) } }
        });
        own.set(Some(save));
        for good in [true, false, true] {
            save.run(good);
            clock.run_due();
        }
        assert_eq!(*seen.borrow(), [0, 0]);
        own.set(None);
    });
}

type Closing = Write<&'static str, OnDrop, OnDrop>;

/// A write in a dialog that has an answer, which is `good` or an error. The
/// drop of this answer runs `then`. The input "cancel" cancels its own run.
fn answered(clock: &TestClock, good: bool, then: impl Fn(Closing, ScopeSlot) + 'static) -> Closing {
    let dialog = scope_slot();
    let own = Rc::new(Cell::new(None::<Closing>));
    let (inner, dropped) = (Rc::clone(&own), Rc::clone(&own));
    let then: Rc<dyn Fn()> = Rc::new(move || then(dropped.get().unwrap(), dialog));
    let nothing: Rc<dyn Fn()> = Rc::new(|| ());
    let save = dialog
        .enter(|| {
            write(move |input, _| {
                if input == "cancel" {
                    inner.get().unwrap().cancel();
                }
                let first = input == "first";
                let answer = OnDrop(Rc::clone(if first { &then } else { &nothing }));
                async move { if good { Ok(answer) } else { Err(answer) } }
            })
        })
        .unwrap();
    own.set(Some(save));
    save.run("first");
    clock.run_due();
    assert_eq!(save.value().with_untracked(Option::is_some), good);
    assert_eq!(save.error().with_untracked(Option::is_some), !good);
    save
}

/// The drop of the old answer closes the dialog, while `input` runs.
fn an_old_answer_that_closes_the_dialog(good: bool, input: &'static str) {
    with_clock(|clock, _: &Api| {
        let save = answered(clock, good, |_, dialog| dialog.clear());
        assert!(save.run(input), "it was sent");
        assert!(!save.run("again"), "the scope is gone");
        clock.run_due();
        assert!(!save.run("again"), "the scope is gone");
        save.cancel();
    });
}

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_in_a_run() {
    an_old_answer_that_closes_the_dialog(true, "second");
}

#[test]
fn the_drop_of_an_old_error_can_end_the_scope_in_a_run() {
    an_old_answer_that_closes_the_dialog(false, "second");
}

// Only a run that its own function cancels still has an old answer.

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_in_a_cancel() {
    an_old_answer_that_closes_the_dialog(true, "cancel");
}

#[test]
fn the_drop_of_an_old_error_can_end_the_scope_in_a_cancel() {
    an_old_answer_that_closes_the_dialog(false, "cancel");
}

#[test]
fn the_drop_of_an_old_answer_can_cancel_the_new_run() {
    with_clock(|clock, _: &Api| {
        for good in [true, false] {
            let save = answered(clock, good, |save, _| save.cancel());
            assert!(save.run("second"));
            assert!(!save.running().get_untracked(), "nothing runs");
            clock.run_due();
            assert!(save.value().with_untracked(Option::is_none));
            assert!(save.error().with_untracked(Option::is_none));
            assert!(save.run("third"));
        }
    });
}

#[test]
fn a_panic_that_follows_another_one_leaves_none_for_later() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let inner = Rc::clone(&own);
        let send = api.function();
        let save = write(move |input, cancel: Cancel| {
            if input == "bad" {
                cancel.on_cancel(|| panic!("simulated: the first"));
                inner.get().unwrap().cancel();
                panic!("simulated: the second");
            }
            send(input, cancel)
        });
        own.set(Some(save));
        assert!(catch_unwind(AssertUnwindSafe(|| save.run("bad"))).is_err());
        assert!(save.run("good"), "no panic comes out here");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), (Some(1), None, false));
        own.set(None);
    });
}

#[test]
fn a_run_from_on_done_that_its_function_cancels_leaves_no_older_result() {
    with_clock(|clock, api: &Api| {
        let own = Own::default();
        let (inner, again) = (Rc::clone(&own), Rc::clone(&own));
        let send = api.function();
        let save = write(move |input, cancel| {
            if input == "cancel" {
                inner.get().unwrap().cancel();
            }
            send(input, cancel)
        })
        .on_done(move |_, _| {
            again.get().unwrap().run("cancel");
        });
        own.set(Some(save));
        save.run("one");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(state(save), EMPTY);
        own.set(None);
    });
}

#[test]
fn of_two_panics_in_a_cancel_the_first_goes_on() {
    with_clock(|_, api: &Api| {
        let save = write(api.function());
        save.run("one");
        let call = next(api);
        call.cancel.on_cancel(|| panic!("simulated: the first"));
        call.cancel.on_cancel(|| panic!("simulated: the second"));
        let panic = catch_unwind(AssertUnwindSafe(|| save.cancel())).unwrap_err();
        assert_eq!(panic.downcast_ref(), Some(&"simulated: the first"));
    });
}
