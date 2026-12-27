//! An app at rest is not woken.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use surface::{Node, Role};
use surface_app::View;
use weave_async::testing::TestClock;
use weave_async::{load, timeout};
use weave_desktop::testing::{Harness, TestWake};
use weave_desktop::{Action, Setup, WeaveApp};
use weave_reactive::{ReadSignal, signal};

/// How long nothing has to come. A slow machine cannot make the test fail. A
/// wake that comes less often than this is not seen.
const QUIET: Duration = Duration::from_secs(2);
/// For what has to come. A test that passes does not wait this long.
const PATIENCE: Duration = Duration::from_secs(30);
const HOUR: Duration = Duration::from_secs(3600);

/// What the test sees of an app.
#[derive(Clone, Default)]
struct Seen {
    /// The calls of the wake function of the host.
    wakes: Arc<AtomicUsize>,
    builds: Rc<std::cell::Cell<usize>>,
}

impl Seen {
    fn read(&self) -> (usize, usize) {
        (self.wakes.load(Ordering::SeqCst), self.builds.get())
    }
}

/// Opens an app that shows the text that `setup` gives.
fn open(seen: &Seen, setup: impl FnOnce(&mut Setup) -> ReadSignal<u32>) -> Harness {
    let (wakes, builds) = (Arc::clone(&seen.wakes), Rc::clone(&seen.builds));
    Harness::open(400.0, 300.0, |wake: TestWake| {
        WeaveApp::new(
            move || {
                wakes.fetch_add(1, Ordering::SeqCst);
                wake.wake();
            },
            |cx| {
                let value = setup(cx);
                move || {
                    builds.set(builds.get() + 1);
                    View::<Action>::new(Node::new(Role::Text, value.get().to_string()).id("value"))
                }
            },
        )
    })
}

fn assert_at_rest(harness: &mut Harness, seen: &Seen, why: &str) {
    let before = seen.read();
    harness.assert_quiet(QUIET, why);
    assert_eq!(seen.read(), before, "{why}");
    assert!(!harness.runtime().needs_frame(), "{why}");
}

#[test]
fn an_app_with_no_timer_gets_no_wake() {
    let seen = Seen::default();
    let mut harness = open(&seen, |_| signal(0).0);

    assert_at_rest(&mut harness, &seen, "there is no timer");
    assert_eq!(seen.read(), (0, 1));
}

#[test]
fn an_app_with_a_far_timer_gets_no_wake() {
    let seen = Seen::default();
    let mut harness = open(&seen, |_| {
        let (value, set_value) = signal(0);
        timeout(HOUR, move |_| set_value.set(1));
        value
    });

    assert_at_rest(&mut harness, &seen, "the timer is due in an hour");
    assert_eq!(seen.read(), (0, 1));
}

#[test]
fn a_far_timer_wakes_the_app_only_when_it_is_due() {
    let _clock = TestClock::install();
    let seen = Seen::default();
    let mut harness = open(&seen, |_| {
        let (value, set_value) = signal(0);
        timeout(HOUR, move |_| set_value.set(1));
        value
    });

    harness.advance(HOUR - Duration::from_millis(1));
    assert_eq!(seen.read().1, 1, "no build before the timer is due");
    harness.advance(Duration::from_millis(1));

    assert_eq!(seen.read().1, 2, "one build when it is due");
}

#[test]
fn an_app_whose_load_has_ended_gets_no_wake() {
    let seen = Seen::default();
    let mut harness = open(&seen, |_| {
        let loaded = load(|| Some(()), |(), _| async { Ok::<u32, ()>(7) });
        let (value, set_value) = signal(0);
        weave_reactive::effect(move || {
            if let Some(found) = loaded.value().with(|found| found.as_ref().copied()) {
                set_value.set(found);
            }
        });
        value
    });
    harness.wait("the loaded value", PATIENCE, |harness| {
        let dom = harness.runtime().dom();
        let id = dom.by_id("value").expect("the view has the value");
        dom.get(id).expect("it is in the DOM").name() == "7"
    });
    harness.settle(QUIET, PATIENCE);

    assert_at_rest(&mut harness, &seen, "the load has ended");
}

#[test]
fn a_load_that_has_ended_leaves_no_timer() {
    let _clock = TestClock::install();
    let seen = Seen::default();
    let mut harness = open(&seen, |_| {
        let loaded = load(|| Some(()), |(), _| async { Ok::<u32, ()>(7) });
        let (value, set_value) = signal(0);
        weave_reactive::effect(move || {
            if let Some(found) = loaded.value().with(|found| found.as_ref().copied()) {
                set_value.set(found);
            }
        });
        value
    });
    harness.advance(Duration::from_secs(1));
    let loaded = seen.read().1;
    assert!(loaded > 1, "the load has ended");

    // Longer than the time limit of a load.
    harness.advance(HOUR);

    assert_eq!(seen.read().1, loaded);
}
