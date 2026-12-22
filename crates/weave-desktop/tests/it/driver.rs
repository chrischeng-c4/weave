//! Timers, loads and writes in an app (ADR 0028, decisions 25 and 42 to 46).

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use surface_app::Runtime;
use weave_async::testing::{Calls, TestClock, kept};
use weave_async::{Write, interval, load, timeout, write};
use weave_desktop::testing::Harness;
use weave_desktop::{Setup, WeaveApp, action};
use weave_reactive::{effect, signal};

use crate::{Count, button, label, shown, window};

/// Long enough for a slow machine. A test that passes does not wait this long.
const PATIENCE: Duration = Duration::from_secs(30);

/// Longer than each real timer here that must not run.
const QUIET: Duration = Duration::from_millis(150);

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// A harness whose app shows the text that `setup` gives.
fn harness<T: Fn() -> String + 'static>(setup: impl FnOnce(&mut Setup) -> T) -> Harness {
    Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let text = setup(cx);
                move || window([label(text())])
            },
        )
    })
}

/// A harness that counts up at each `every`.
fn ticking(every: Duration) -> Harness {
    harness(|_| {
        let (count, set_count) = signal(0);
        interval(every, move |_| set_count.update(|n| *n += 1));
        move || count.get().to_string()
    })
}

/// An answer that another thread gives.
#[derive(Clone, Default)]
struct Reply(Arc<Mutex<(Option<u32>, Option<Waker>)>>);

impl Reply {
    fn give(&self, value: u32) {
        let mut reply = self.0.lock().unwrap();
        reply.0 = Some(value);
        if let Some(waker) = reply.1.take() {
            waker.wake();
        }
    }

    fn wait(&self) -> impl Future<Output = Result<u32, ()>> + use<> {
        let reply = self.clone();
        poll_fn(move |cx| {
            let mut reply = reply.0.lock().unwrap();
            if let Some(value) = reply.0.take() {
                return Poll::Ready(Ok(value));
            }
            reply.1 = Some(cx.waker().clone());
            Poll::Pending
        })
    }
}

// With the test clock.

#[test]
fn a_timeout_changes_the_view_with_no_input() {
    let _clock = TestClock::install();
    let mut harness = harness(|_| {
        let (text, set_text) = signal("waits");
        timeout(Duration::from_secs(3600), move |_| set_text.set("over"));
        move || text.get().to_owned()
    });

    harness.advance(Duration::from_secs(3599));
    assert_eq!(shown(harness.runtime()), "waits");
    harness.advance(Duration::from_secs(1));
    assert_eq!(shown(harness.runtime()), "over");
}

#[test]
fn an_answer_from_a_thread_changes_the_view_with_no_input() {
    let _clock = TestClock::install();
    let reply = Reply::default();
    let waits = reply.clone();
    let mut harness = harness(|_| {
        let loaded = load(|| Some(1), move |_, _| waits.wait());
        move || format!("{:?}", loaded.value().get())
    });
    harness.advance(Duration::ZERO);
    assert_eq!(shown(harness.runtime()), "None");

    let thread = thread::spawn(move || reply.give(7));
    harness.wait("the answer", PATIENCE, |harness| {
        shown(harness.runtime()) == "Some(7)"
    });
    thread.join().unwrap();
}

#[test]
fn advance_wakes_and_draws_the_app_at_each_due_time() {
    let _clock = TestClock::install();
    let (changes, views) = (Count::default(), Count::default());
    let (changed, built) = (changes.clone(), views.clone());
    let mut harness = harness(|cx| {
        let (count, set_count) = signal(0);
        interval(ms(10), move |_| set_count.update(|n| *n += 1));
        cx.after_change(move || changed.add());
        move || {
            built.add();
            count.get().to_string()
        }
    });
    let before = views.get();

    harness.advance(ms(35));

    assert_eq!(shown(harness.runtime()), "3");
    assert_eq!(changes.get(), 3);
    assert_eq!(views.get() - before, 3, "one view at each due time");
    harness.assert_quiet(ms(20), "advance left no wake");
    harness.advance(ms(5));
    assert_eq!(shown(harness.runtime()), "4", "the clock stands at the end");
}

#[test]
fn a_timer_that_a_timer_sets_runs_in_the_same_advance() {
    let _clock = TestClock::install();
    let mut harness = harness(|_| {
        let (text, set_text) = signal("none");
        timeout(ms(10), move |_| {
            set_text.set("first");
            timeout(Duration::ZERO, move |_| {
                timeout(ms(10), move |_| set_text.set("last"));
            });
        });
        move || text.get().to_owned()
    });

    harness.advance(ms(20));

    assert_eq!(shown(harness.runtime()), "last");
}

/// The hook runs after the driver, so its write is ready only after that run.
#[test]
fn advance_finishes_what_after_change_starts() {
    let _clock = TestClock::install();
    let mut harness = harness(|cx| {
        let (due, set_due) = signal(false);
        let save = write(|(), _| async { Ok::<_, ()>("saved") });
        timeout(ms(10), move |_| set_due.set(true));
        cx.after_change(move || {
            if due.get_untracked() && save.value().get_untracked().is_none() {
                save.run(());
            }
        });
        move || format!("{:?}", save.value().get())
    });

    harness.advance(ms(10));

    assert_eq!(shown(harness.runtime()), "Some(\"saved\")");
    harness.assert_quiet(ms(20), "the wake of the write was taken");
}

#[test]
fn advance_takes_a_wake_that_waits() {
    let _clock = TestClock::install();
    let mut sender = None;
    let mut harness = harness(|cx| {
        let (text, set_text) = signal(0);
        sender = Some(cx.sender(move |value: u32| set_text.set(value)));
        move || text.get().to_string()
    });
    sender.expect("setup ran").send(5);

    harness.advance(Duration::ZERO);

    assert_eq!(shown(harness.runtime()), "5");
    harness.assert_quiet(ms(20), "the wake was taken");
}

#[test]
fn the_title_and_after_change_follow_a_timer() {
    let _clock = TestClock::install();
    let titles = Count::default();
    let read = titles.clone();
    let mut harness = harness(|cx| {
        let (name, set_name) = signal("Empty");
        cx.title_from(move || {
            read.add();
            name.get().to_owned()
        });
        timeout(ms(10), move |_| set_name.set("Loaded"));
        String::new
    });
    let before = titles.get();

    harness.runtime_mut().wake().unwrap();
    assert_eq!(titles.get(), before, "nothing was due");
    harness.advance(ms(10));

    use surface_app::Application;
    assert_eq!(harness.runtime().app().title(), "Loaded");
    assert_eq!(titles.get(), before + 1);
}

#[test]
fn an_action_a_hook_and_a_receiver_can_set_a_timer() {
    let _clock = TestClock::install();
    let done = Rc::new(RefCell::new(Vec::new()));
    let note = |name: &'static str| {
        let done = Rc::clone(&done);
        move || {
            let done = Rc::clone(&done);
            timeout(ms(10), move |_| done.borrow_mut().push(name));
        }
    };
    let (act, resized, received, attached) = (
        note("action"),
        note("resize"),
        note("receiver"),
        note("attach"),
    );
    let mut sender = None;
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                cx.attach_queue(move |_| attached());
                cx.viewport_changed(move |width, _| {
                    if width > 400.0 {
                        resized();
                    }
                    false
                });
                sender = Some(cx.sender(move |(): ()| received()));
                let act = action(act);
                move || window([button("act", act.clone())])
            },
        )
    });
    harness.runtime_mut().activate("act").unwrap();
    harness.resize(500.0, 300.0);
    sender.expect("setup ran").send(());
    harness.advance(Duration::ZERO);

    harness.advance(ms(10));

    assert_eq!(
        *done.borrow(),
        ["attach", "action", "resize", "receiver"],
        "each of them has the driver of the app"
    );
}

#[test]
fn a_timer_of_the_view_function_ends_with_its_view() {
    let _clock = TestClock::install();
    let ran = Rc::new(RefCell::new(Vec::new()));
    let note = Rc::clone(&ran);
    let mut harness = harness(|_| {
        let (count, set_count) = signal(0);
        timeout(ms(5), move |_| set_count.set(1));
        move || {
            let (note, count) = (Rc::clone(&note), count.get());
            timeout(ms(10), move |_| note.borrow_mut().push(count));
            count.to_string()
        }
    });
    let newer = TestClock::install();
    // The first view is still kept while the second one is built. The third
    // build ends it.
    harness.advance(ms(5));
    harness.runtime_mut().wake().unwrap();

    newer.advance(ms(100));
    assert!(
        ran.borrow().is_empty(),
        "the view uses the driver of its app"
    );
    harness.advance(ms(10));

    assert!(!ran.borrow().is_empty());
    assert!(ran.borrow().iter().all(|count| *count == 1), "{ran:?}");
}

#[test]
fn two_harnesses_with_their_own_clocks_do_not_mix() {
    let _first_clock = TestClock::install();
    let mut first = ticking(ms(10));
    let _second_clock = TestClock::install();
    let mut second = ticking(ms(10));

    first.advance(ms(20));
    assert_eq!(shown(first.runtime()), "2");
    assert_eq!(shown(second.runtime()), "0");
    second.advance(ms(50));
    assert_eq!(shown(first.runtime()), "2");
    assert_eq!(shown(second.runtime()), "5");
}

#[test]
fn an_app_keeps_its_clock_after_another_one_is_gone() {
    let _clock = TestClock::install();
    let mut first = ticking(ms(10));
    drop(TestClock::install());

    first.advance(ms(10));

    assert_eq!(shown(first.runtime()), "1");
}

#[test]
#[should_panic(expected = "`Harness::advance` needs a `TestClock`")]
fn advance_without_a_clock_panics() {
    ticking(ms(10)).advance(ms(10));
}

#[test]
#[should_panic(expected = "starts again without an end")]
fn a_timer_of_zero_without_an_end_does_not_hold_advance() {
    let _clock = TestClock::install();
    let mut harness = harness(|_| {
        timeout(Duration::ZERO, |timer| timer.restart());
        String::new
    });

    harness.advance(ms(1));
}

#[test]
fn the_end_of_the_last_app_of_a_clock_drops_its_writes() {
    let _clock = TestClock::install();
    let calls = Calls::<u32, Result<u32, ()>>::new();
    let app = || {
        let send = calls.function();
        harness(|_| {
            let save = write(send);
            assert!(save.run(1));
            interval(ms(10), |_| {});
            String::new
        })
    };
    let (first, second) = (app(), app());
    let (one, two) = (calls.next().unwrap(), calls.next().unwrap());

    drop(first);
    assert!(kept() > 0);
    drop(second);

    assert_eq!(kept(), 0);
    // Nobody waits for them any more.
    one.answer(Ok(1));
    two.answer(Ok(2));
}

/// The write of an app, for the test.
type Saved = Rc<Cell<Option<Write<u32, u32, ()>>>>;

/// An app with a write, a reader of its state that is an effect, and a button
/// that cancels the write.
fn saving(
    seen: &Rc<RefCell<Vec<bool>>>,
    calls: &Calls<u32, Result<u32, ()>>,
    save: &Saved,
) -> Harness {
    let (seen, send, save) = (Rc::clone(seen), calls.function(), Rc::clone(save));
    Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |_| {
                let write = write(send);
                save.set(Some(write));
                assert!(write.run(1));
                effect(move || seen.borrow_mut().push(write.running().get()));
                let cancel = action(move || write.cancel());
                move || {
                    window([
                        label(format!("{:?}", write.value().get())),
                        button("cancel", cancel.clone()),
                    ])
                }
            },
        )
    })
}

#[test]
fn a_panic_of_on_done_comes_out_of_the_wake_and_the_view_is_right() {
    let _clock = TestClock::install();
    let (seen, calls, save) = (Rc::default(), Calls::new(), Rc::default());
    let mut harness = saving(&seen, &calls, &save);
    save.get().unwrap().on_done(|_, _| panic!("simulated"));
    harness.advance(Duration::ZERO);
    calls.next().unwrap().answer(Ok(7));

    let ended = catch_unwind(AssertUnwindSafe(|| harness.runtime_mut().wake()));

    assert!(ended.is_err());
    assert_eq!(*seen.borrow(), [true, false], "the reader ran");
    harness.runtime_mut().flush().unwrap();
    assert_eq!(shown(harness.runtime()), "Some(7)");
}

#[test]
fn a_panic_of_on_cancel_comes_out_of_the_action_and_the_view_is_right() {
    let _clock = TestClock::install();
    let (seen, calls, save) = (Rc::default(), Calls::new(), Rc::default());
    let mut harness = saving(&seen, &calls, &save);
    harness.advance(Duration::ZERO);
    let call = calls.next().unwrap();
    call.cancel.on_cancel(|| panic!("simulated"));

    let ended = catch_unwind(AssertUnwindSafe(|| {
        harness.runtime_mut().activate("cancel")
    }));

    assert!(ended.is_err());
    assert_eq!(*seen.borrow(), [true, false], "the reader ran");
    assert!(save.get().unwrap().run(2), "the write is usable");
}

// With the real host.

/// A runtime on the real host, and the times of its wakes.
fn real<T: Fn() -> String + 'static>(
    setup: impl FnOnce(&mut Setup) -> T,
) -> (Runtime<WeaveApp>, Receiver<Instant>) {
    let (woken, wakes) = mpsc::channel();
    let app = WeaveApp::new(
        move || {
            let _ = woken.send(Instant::now());
        },
        |cx| {
            let text = setup(cx);
            move || window([label(text())])
        },
    );
    (Runtime::new(app).unwrap(), wakes)
}

#[test]
fn a_real_timer_wakes_the_app_once_and_not_early() {
    let start = Instant::now();
    let (mut runtime, wakes) = real(|_| {
        let (text, set_text) = signal("waits");
        timeout(ms(30), move |_| set_text.set("over"));
        move || text.get().to_owned()
    });

    let woken = wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    assert!(woken - start >= ms(30), "{:?}", woken - start);
    assert_eq!(shown(&runtime), "waits");
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "over");
    assert!(wakes.recv_timeout(QUIET).is_err(), "no timer is left");
}

#[test]
fn a_real_interval_wakes_the_app_again() {
    let (mut runtime, wakes) = real(|_| {
        let (count, set_count) = signal(0);
        interval(ms(5), move |_| set_count.update(|n| *n += 1));
        move || count.get().to_string()
    });

    for _ in 0..3 {
        wakes.recv_timeout(PATIENCE).expect("the interval wakes");
        runtime.wake().unwrap();
    }

    assert!(shown(&runtime).parse::<u32>().unwrap() >= 3);
}

#[test]
fn a_wake_of_another_thing_leaves_the_real_timer() {
    let (mut runtime, wakes) = real(|_| {
        let (text, set_text) = signal("waits");
        timeout(ms(60), move |_| set_text.set("over"));
        move || text.get().to_owned()
    });
    runtime.wake().unwrap();
    assert_eq!(shown(&runtime), "waits");

    wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "over");
}

#[test]
fn a_timer_that_is_removed_does_not_wake_the_app() {
    let (_runtime, wakes) = real(|_| {
        timeout(ms(30), |_| {}).cancel();
        String::new
    });

    assert!(wakes.recv_timeout(QUIET).is_err());
}

#[test]
fn the_wake_moves_to_the_timer_that_is_left() {
    let start = Instant::now();
    let (_runtime, wakes) = real(|_| {
        let first = timeout(ms(20), |_| {});
        timeout(ms(100), |_| {});
        first.cancel();
        String::new
    });

    let woken = wakes.recv_timeout(PATIENCE).expect("the other one wakes");
    assert!(woken - start >= ms(100), "{:?}", woken - start);
}

#[test]
fn an_earlier_timer_wakes_the_app_first() {
    let (mut runtime, wakes) = real(|_| {
        let (text, set_text) = signal("waits");
        timeout(Duration::from_secs(3600), move |_| set_text.set("late"));
        timeout(ms(10), move |_| set_text.set("early"));
        move || text.get().to_owned()
    });

    wakes.recv_timeout(PATIENCE).expect("the earlier one wakes");
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "early");
}

#[test]
fn a_time_without_an_end_does_not_wake_the_app() {
    let (_runtime, wakes) = real(|_| {
        timeout(Duration::MAX, |_| {});
        String::new
    });

    assert!(wakes.recv_timeout(ms(50)).is_err());
}

#[test]
fn an_answer_from_a_thread_wakes_the_real_app() {
    let reply = Reply::default();
    let waits = reply.clone();
    let (mut runtime, wakes) = real(|_| {
        let loaded = load(|| Some(1), move |_, _| waits.wait());
        move || format!("{:?}", loaded.value().get())
    });
    let thread = thread::spawn(move || reply.give(7));

    while shown(&runtime) != "Some(7)" {
        wakes.recv_timeout(PATIENCE).expect("the answer wakes");
        runtime.wake().unwrap();
    }
    thread.join().unwrap();
}

#[test]
fn a_real_timer_of_zero_gives_the_host_its_turn() {
    let (mut runtime, wakes) = real(|_| {
        let (count, set_count) = signal(0);
        timeout(Duration::ZERO, move |timer| {
            set_count.update(|n| *n += 1);
            timer.restart();
        });
        move || count.get().to_string()
    });

    for turn in 1..=3 {
        wakes.recv_timeout(PATIENCE).expect("each run asks again");
        runtime.wake().unwrap();
        assert_eq!(shown(&runtime), (turn * 1000).to_string());
    }
}

#[test]
fn the_end_of_the_real_app_drops_all_and_ends_its_thread() {
    let calls = Calls::<u32, Result<u32, ()>>::new();
    let send = calls.function();
    let held = Rc::new(());
    let (in_timer, in_write) = (Rc::clone(&held), Rc::clone(&held));
    let alive = Arc::new(());
    let in_wake = Arc::clone(&alive);
    let app = WeaveApp::new(
        move || {
            let _ = &in_wake;
        },
        |_| {
            timeout(Duration::from_secs(3600), move |_| {
                let _ = &in_timer;
            });
            let save = write(move |input, cancel| {
                let (answer, held) = (send(input, cancel), Rc::clone(&in_write));
                async move {
                    let _held = held;
                    answer.await
                }
            });
            assert!(save.run(1));
            || window([])
        },
    );
    let runtime = Runtime::new(app).unwrap();
    assert!(Rc::strong_count(&held) > 1);

    drop(runtime);

    assert_eq!(
        Rc::strong_count(&held),
        1,
        "the timer and the write are gone"
    );
    let end = Instant::now() + PATIENCE;
    while Arc::strong_count(&alive) > 1 {
        assert!(
            Instant::now() < end,
            "the thread still has the wake function"
        );
        thread::sleep(ms(1));
    }
}

#[test]
fn an_app_on_the_real_host_leaves_no_driver_behind() {
    let (runtime, _wakes) = real(|_| {
        timeout(Duration::from_secs(3600), |_| {});
        String::new
    });
    drop(runtime);

    let save = write(|(), _| async { Ok::<_, ()>(()) });
    assert!(!save.run(()), "the test itself has no driver");
}
