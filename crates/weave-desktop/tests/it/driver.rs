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
use weave_desktop::{Sender, Setup, WeaveApp, action};
use weave_reactive::{effect, on_cleanup, signal};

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
fn advance_takes_a_wake_that_a_timer_causes() {
    let _clock = TestClock::install();
    let mut harness = harness(|cx| {
        let (text, set_text) = signal(0);
        let sender = cx.sender(move |value: u32| {
            // It counts from the time of the receiver.
            timeout(ms(10), move |_| set_text.set(value));
        });
        timeout(ms(10), move |_| {
            sender.send(5);
        });
        move || text.get().to_string()
    });

    harness.advance(ms(19));
    assert_eq!(shown(harness.runtime()), "0");
    harness.advance(ms(1));
    assert_eq!(shown(harness.runtime()), "5");
}

#[test]
fn a_receiver_that_wakes_its_app_again_does_not_hold_advance() {
    let _clock = TestClock::install();
    let count = Count::default();
    let counts = count.clone();
    let mut harness = harness(|cx| {
        let slot = Rc::new(RefCell::new(None::<Sender<()>>));
        let again = Rc::clone(&slot);
        let sender = cx.sender(move |(): ()| {
            counts.add();
            if let Some(sender) = &*again.borrow() {
                sender.send(());
            }
        });
        sender.send(());
        *slot.borrow_mut() = Some(sender);
        String::new
    });

    harness.advance(ms(1));

    assert!(count.get() > 0);
}

/// The order of the browser: an effect runs before the next timer.
#[test]
fn an_effect_between_two_timers_can_cancel_the_second() {
    let _clock = TestClock::install();
    let ran = Count::default();
    let count = ran.clone();
    let mut harness = harness(|_| {
        let (stop, set_stop) = signal(false);
        timeout(ms(10), move |_| set_stop.set(true));
        let second = timeout(ms(10), move |_| count.add());
        effect(move || {
            if stop.get() {
                second.cancel();
            }
        });
        String::new
    });

    harness.advance(ms(10));

    assert_eq!(ran.get(), 0);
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

fn title(harness: &Harness) -> &str {
    use surface_app::Application;
    harness.runtime().app().title()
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
            move |cx| {
                let write = write(send);
                cx.title_from(move || write.running().get().to_string());
                save.set(Some(write));
                assert!(write.run(1));
                effect(move || seen.borrow_mut().push(write.running().get()));
                let cancel = action(move || write.cancel());
                move || {
                    window([
                        label(format!(
                            "{:?} {}",
                            write.value().get(),
                            write.running().get()
                        )),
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
    assert_eq!(title(&harness), "false", "the title follows");
    harness.runtime_mut().flush().unwrap();
    assert_eq!(shown(harness.runtime()), "Some(7) false");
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
    assert_eq!(title(&harness), "false", "the title follows");
    harness.runtime_mut().flush().unwrap();
    assert_eq!(shown(harness.runtime()), "None false");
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

/// Runs `f` again until it takes less than `limit`. A timer of that time then
/// was not due while `f` ran, however slow the machine is.
fn in_time<R>(limit: Duration, f: impl Fn() -> R) -> R {
    let end = Instant::now() + PATIENCE;
    loop {
        let start = Instant::now();
        let result = f();
        if start.elapsed() < limit {
            return result;
        }
        assert!(Instant::now() < end, "the machine is never fast enough");
    }
}

/// Waits until nobody but the test holds `alive`.
fn wait_until_free(alive: &Arc<()>) {
    let end = Instant::now() + PATIENCE;
    while Arc::strong_count(alive) > 1 {
        assert!(Instant::now() < end, "the thread has the wake function");
        thread::sleep(ms(1));
    }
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
    let (mut runtime, wakes) = in_time(ms(60), || {
        let (mut runtime, wakes) = real(|_| {
            let (text, set_text) = signal("waits");
            timeout(ms(60), move |_| set_text.set("over"));
            move || text.get().to_owned()
        });
        runtime.wake().unwrap();
        (runtime, wakes)
    });
    assert_eq!(shown(&runtime), "waits");

    wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "over");
}

#[test]
fn a_timer_that_is_removed_does_not_wake_the_app() {
    let (_runtime, wakes) = in_time(ms(30), || {
        real(|_| {
            timeout(ms(30), |_| {}).cancel();
            String::new
        })
    });

    assert!(wakes.recv_timeout(QUIET).is_err());
}

#[test]
fn the_wake_moves_to_the_timer_that_is_left() {
    let start = Cell::new(Instant::now());
    let (_runtime, wakes) = in_time(ms(20), || {
        start.set(Instant::now());
        real(|_| {
            let first = timeout(ms(20), |_| {});
            timeout(ms(100), |_| {});
            first.cancel();
            String::new
        })
    });

    let woken = wakes.recv_timeout(PATIENCE).expect("the other one wakes");
    let after = woken - start.get();
    assert!(after >= ms(100), "{after:?}");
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
    wait_until_free(&alive);
}

#[test]
fn a_panic_in_setup_or_in_a_cleanup_still_ends_the_thread() {
    for in_setup in [true, false] {
        let (alive, held) = (Arc::new(()), Rc::new(()));
        let (in_wake, in_timer) = (Arc::clone(&alive), Rc::clone(&held));
        let ended = catch_unwind(AssertUnwindSafe(|| {
            let app = WeaveApp::new(
                move || {
                    let _ = &in_wake;
                },
                |_| {
                    let act = action(move || {
                        let held = Rc::clone(&in_timer);
                        timeout(Duration::from_secs(3600), move |_| drop(Rc::clone(&held)));
                    });
                    timeout(Duration::from_secs(3600), |_| {});
                    assert!(!in_setup, "simulated");
                    on_cleanup(|| panic!("simulated"));
                    move || window([button("act", act.clone())])
                },
            );
            let mut runtime = Runtime::new(app).unwrap();
            runtime.activate("act").unwrap();
            drop(runtime);
        }));

        assert!(ended.is_err());
        assert_eq!(Rc::strong_count(&held), 1, "in setup: {in_setup}");
        wait_until_free(&alive);
    }
}

#[test]
fn the_end_of_the_app_goes_from_the_receivers_to_the_timers() {
    struct Says(&'static str, Rc<RefCell<Vec<&'static str>>>);
    impl Drop for Says {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }
    let log = Rc::default();
    let says = |name| Says(name, Rc::clone(&log));
    let (receiver, hook, scoped, timer) =
        (says("receiver"), says("hook"), says("scope"), says("timer"));
    let timer = RefCell::new(Some(timer));
    let (mut runtime, _wakes) = real(|cx| {
        let _ = cx.sender(move |(): ()| {
            let _ = &receiver;
        });
        cx.attach_queue(move |_| {
            let timer = timer.take();
            timeout(Duration::from_secs(3600), move |_| {
                let _ = &timer;
            });
        });
        cx.after_change(move || {
            let _ = &hook;
        });
        on_cleanup(move || drop(scoped));
        String::new
    });
    runtime.wake().unwrap();

    drop(runtime);

    assert_eq!(*log.borrow(), ["receiver", "hook", "scope", "timer"]);
}

/// The wake function of a host can take its time. The UI thread sets timers
/// meanwhile.
#[test]
fn the_ui_thread_does_not_wait_for_the_wake_function() {
    let (started, starts) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel::<()>();
    let may_go_on = Mutex::new(may_go_on);
    let (told, tells) = mpsc::channel();
    let app = WeaveApp::new(
        move || {
            let _ = started.send(());
            let released = may_go_on.lock().unwrap().recv_timeout(PATIENCE);
            let _ = told.send(released.is_ok());
        },
        |_| {
            // Another next due time: the host hears of it.
            let first = timeout(ms(1), |_| {});
            let act = action(move || first.cancel());
            move || window([button("act", act.clone())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    starts.recv_timeout(PATIENCE).expect("the timer wakes");

    runtime.activate("act").unwrap();
    go_on.send(()).unwrap();

    assert!(tells.recv_timeout(PATIENCE).unwrap(), "the action waited");
}

#[test]
fn a_function_that_surface_reads_has_the_driver_of_the_app() {
    use surface_app::Application;
    let ran = Rc::new(RefCell::new(Vec::new()));
    let note = |name: &'static str| {
        let ran = Rc::clone(&ran);
        move || {
            let ran = Rc::clone(&ran);
            timeout(Duration::ZERO, move |_| ran.borrow_mut().push(name));
        }
    };
    let (title, scale, shortcuts) = (note("title"), note("scale"), note("shortcuts"));
    let mut app = WeaveApp::new(
        || {},
        |cx| {
            cx.title_from(move || {
                title();
                String::new()
            });
            cx.text_scale_from(move || {
                scale();
                1.0
            });
            cx.shortcuts(move || {
                shortcuts();
                Vec::new()
            });
            || window([])
        },
    );
    let _ = (app.text_scale(), app.shortcuts());

    app.wake();

    assert_eq!(*ran.borrow(), ["title", "scale", "shortcuts"]);
}

#[test]
fn a_cleanup_of_the_view_has_the_driver_of_the_app() {
    let ran = Count::default();
    let count = ran.clone();
    let (mut runtime, wakes) = real(|_| {
        move || {
            let count = count.clone();
            on_cleanup(move || {
                timeout(Duration::ZERO, move |_| count.add());
            });
            String::new()
        }
    });
    // The third view ends the scope of the first one.
    runtime.wake().unwrap();
    runtime.wake().unwrap();

    wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    runtime.wake().unwrap();

    assert!(ran.get() > 0);
}

#[test]
fn a_panic_in_a_receiver_does_not_lose_a_timer() {
    let mut sender = None;
    let (mut runtime, wakes) = real(|cx| {
        let (text, set_text) = signal("waits");
        sender = Some(cx.sender(|(): ()| panic!("simulated")));
        timeout(ms(1), move |_| set_text.set("over"));
        move || text.get().to_owned()
    });
    wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    sender.expect("setup ran").send(());

    let ended = catch_unwind(AssertUnwindSafe(|| runtime.wake()));

    assert!(ended.is_err());
    runtime.flush().unwrap();
    assert_eq!(shown(&runtime), "over");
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

#[test]
fn a_panic_in_a_receiver_leaves_the_other_receivers_and_the_readers() {
    let (mut first, mut second, mut third) = (None, None, None);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let reads = Rc::clone(&seen);
    let (mut runtime, _wakes) = real(|cx| {
        let (sum, set_sum) = signal(0);
        effect(move || reads.borrow_mut().push(sum.get()));
        first = Some(cx.sender(move |value: u32| set_sum.update(|sum| *sum += value)));
        second = Some(cx.sender(|(): ()| panic!("the first one")));
        third = Some(cx.sender(move |value: u32| {
            set_sum.update(|sum| *sum += value);
            panic!("the second one");
        }));
        move || sum.get().to_string()
    });
    first.expect("setup ran").send(1);
    second.expect("setup ran").send(());
    third.expect("setup ran").send(2);

    let ended = catch_unwind(AssertUnwindSafe(|| runtime.wake()));

    let panic = ended.unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"the first one"));
    assert_eq!(*seen.borrow(), [0, 3], "the reader ran one time");
    runtime.flush().unwrap();
    assert_eq!(shown(&runtime), "3");
}

#[test]
fn a_cleanup_at_the_end_of_the_app_adds_nothing_to_another_driver() {
    let (runtime, _wakes) = real(|_| {
        on_cleanup(|| {
            timeout(ms(1), |_| {});
        });
        String::new
    });
    let _clock = TestClock::install();

    drop(runtime);

    assert_eq!(kept(), 0);
}

#[test]
fn a_panic_in_a_reader_does_not_lose_a_timer() {
    let mut sender = None;
    let (mut runtime, wakes) = real(|cx| {
        let (text, set_text) = signal("waits");
        let (sent, set_sent) = signal(false);
        effect(move || assert!(!sent.get(), "simulated"));
        sender = Some(cx.sender(move |(): ()| set_sent.set(true)));
        timeout(ms(1), move |_| set_text.set("over"));
        move || text.get().to_owned()
    });
    wakes.recv_timeout(PATIENCE).expect("the timer wakes");
    sender.expect("setup ran").send(());

    let ended = catch_unwind(AssertUnwindSafe(|| runtime.wake()));

    assert!(ended.is_err());
    runtime.flush().unwrap();
    assert_eq!(shown(&runtime), "over");
}

#[test]
fn a_panic_in_a_receiver_leaves_the_later_values_of_its_sender() {
    let mut sender = None;
    let got = Rc::new(RefCell::new(Vec::new()));
    let gets = Rc::clone(&got);
    let (mut runtime, wakes) = real(|cx| {
        let slot = Rc::new(RefCell::new(None::<Sender<u32>>));
        let again = Rc::clone(&slot);
        let made = cx.sender(move |value: u32| {
            gets.borrow_mut().push(value);
            if value == 2 {
                // This one comes during the wake: it waits for the next.
                again.borrow().as_ref().unwrap().send(4);
            }
            assert!(value == 2 || value == 4, "simulated {value}");
        });
        *slot.borrow_mut() = Some(made.clone());
        sender = Some(made);
        String::new
    });
    let sender = sender.expect("setup ran");
    for value in [1, 2, 3] {
        sender.send(value);
    }

    let panic = catch_unwind(AssertUnwindSafe(|| runtime.wake())).unwrap_err();

    assert_eq!(panic.downcast_ref::<String>().unwrap(), "simulated 1");
    assert_eq!(*got.borrow(), [1, 2, 3]);
    assert_eq!(wakes.try_iter().count(), 4, "one for each value");
    runtime.wake().unwrap();
    assert_eq!(*got.borrow(), [1, 2, 3, 4]);
}
