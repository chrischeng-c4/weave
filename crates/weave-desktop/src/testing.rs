//! A [`WeaveApp`] in a test: mounted with no window, with its wakes.
//!
//! Data from a thread arrives through a [`crate::Sender`] or a
//! [`crate::Notifier`], and both call the wake function of the host. A test has
//! no host. A [`Harness`] stands in for it: it holds the
//! `surface_app::Runtime`, gives the app a [`TestWake`], and runs the app when
//! the wake comes.
//!
//! ```
//! use std::thread;
//! use std::time::Duration;
//!
//! use surface::{Node, Role};
//! use surface_app::View;
//! use weave_desktop::testing::Harness;
//! use weave_desktop::{Action, WeaveApp};
//! use weave_reactive::signal;
//!
//! let mut harness = Harness::open(800.0, 600.0, |wake| {
//!     WeaveApp::new(
//!         move || wake.wake(),
//!         |cx| {
//!             let (found, set_found) = signal(0);
//!             let sender = cx.sender(move |value: u32| set_found.set(value));
//!             thread::spawn(move || sender.send(7));
//!             move || {
//!                 let label = format!("found {}", found.get());
//!                 View::<Action>::new(Node::new(Role::Text, label).id("found"))
//!             }
//!         },
//!     )
//! });
//!
//! harness.wait("the result", Duration::from_secs(10), |harness| {
//!     let dom = harness.runtime().dom();
//!     let id = dom.by_id("found").expect("the view has the text");
//!     dom.get(id).expect("it is in the DOM").name() == "found 7"
//! });
//! ```
//!
//! Keys, actions and input are the methods of the runtime itself, through
//! [`Harness::runtime_mut`]. Call [`Harness::draw`] after them when the test
//! needs a new frame.
//!
//! # What the harness does as the host does
//!
//! - Many calls of [`TestWake::wake`] before the harness takes the wake give one
//!   `Runtime::wake`.
//! - The mark of a pending wake is cleared before the app runs, so a wake that
//!   comes during the run is taken the next time.
//! - [`Harness::open`], [`Harness::take_wake`] and [`Harness::draw`] draw frames
//!   while the runtime asks for one, at most 8 frames at a time.
//!
//! # What it does not do
//!
//! - It does not hold a wake for a frame. With
//!   [`crate::Setup::wake_on_redraw`] the host runs a held wake just before it
//!   draws, or, while the window cannot draw, at most about 60 times a second;
//!   the harness always runs it at once, and then draws. So the app
//!   sees the same wake, but input cannot come before a held one.
//!   `Application::wake_is_urgent` is not read.
//! - [`Harness::key_stroke`] routes a key press in the order of the host,
//!   returning the [`surface_app::KeyOutcome`] for the caller to dispatch or
//!   handle clipboard actions.
//! - It sets no clock by itself. Only [`Harness::step`] sets one, with the
//!   time of the test.
//! - It does not close: read `Runtime::take_close` after an action that closes
//!   the window.
//! - It draws nothing on a screen, and its text is a fixed 8 by 16 cell.
//! - The time that it waits for a wake is real. A timeout that is short can fail
//!   on a slow machine.
//!
//! # The time of timers, loads and writes
//!
//! Install a `weave_async::testing::TestClock` before the app is made, and keep
//! it. The timers of the app then wait for [`Harness::advance`].
//!
//! ```
//! use std::time::Duration;
//!
//! use surface::{Node, Role};
//! use surface_app::View;
//! use weave_async::testing::TestClock;
//! use weave_async::timeout;
//! use weave_desktop::testing::Harness;
//! use weave_desktop::{Action, WeaveApp};
//! use weave_reactive::signal;
//!
//! let _clock = TestClock::install();
//! let mut harness = Harness::open(800.0, 600.0, |wake| {
//!     WeaveApp::new(
//!         move || wake.wake(),
//!         |_| {
//!             let (text, set_text) = signal("saved");
//!             timeout(Duration::from_secs(3), move |_| set_text.set(""));
//!             move || View::<Action>::new(Node::new(Role::Text, text.get()).id("note"))
//!         },
//!     )
//! });
//!
//! harness.advance(Duration::from_secs(3));
//!
//! let dom = harness.runtime().dom();
//! let id = dom.by_id("note").expect("the view has the text");
//! assert_eq!(dom.get(id).expect("it is in the DOM").name(), "");
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use surface::{ExtendedDisplayList, TextMeasurer};
use surface_app::{Key, KeyOutcome, KeyStroke, Runtime};

use crate::app::WeaveApp;

/// The most frames that one draw makes. A runtime that still asks for a
/// frame after them has an animation that does not end.
const MOST_FRAMES: usize = 8;

/// The most wakes that one time of [`Harness::advance`] needs. Each runs up to
/// 1,000 timers and futures.
const MOST_WAKES: usize = 100;

/// Stands in for the `WakeHandle` of the native host. Give it to
/// [`WeaveApp::new`] as `move || wake.wake()`.
#[derive(Clone)]
pub struct TestWake(Arc<Inner>);

struct Inner {
    pending: AtomicBool,
    notify: mpsc::Sender<()>,
}

impl TestWake {
    fn new() -> (Self, Receiver<()>) {
        let (notify, wakes) = mpsc::channel();
        let inner = Inner {
            pending: AtomicBool::new(false),
            notify,
        };
        (Self(Arc::new(inner)), wakes)
    }

    /// Asks the harness for one `Runtime::wake`, from any thread.
    pub fn wake(&self) {
        if !self.0.pending.swap(true, Ordering::AcqRel) {
            // The harness can be gone. A late wake is then ignored.
            let _ = self.0.notify.send(());
        }
    }

    fn acknowledge(&self) {
        // A swap, so that the app sees what a thread wrote before a `wake`
        // that found the mark already set.
        self.0.pending.swap(false, Ordering::AcqRel);
    }
}

// `surface::testing::FixedMetrics` (chrischeng-c4/surface#159) should replace this
// when the pinned Surface revision has it.
struct Cell8x16;

impl TextMeasurer for Cell8x16 {
    fn measure(&mut self, text: &str, _: f32, _: Option<f32>) -> (f32, f32) {
        (text.chars().count() as f32 * 8.0, 16.0)
    }
}

/// A [`WeaveApp`] in a `surface_app::Runtime`, with its wakes. It needs no
/// window.
pub struct Harness {
    runtime: Runtime<WeaveApp>,
    /// Keeps the channel of `wakes` open, also when the app drops its own.
    wake: TestWake,
    wakes: Receiver<()>,
    size: (f32, f32),
    frame: ExtendedDisplayList,
}

impl Harness {
    /// Makes the app and draws it in a window of `width` by `height`.
    ///
    /// It draws as [`Harness::draw`] does, so what
    /// [`crate::Setup::viewport_changed`],
    /// [`crate::Setup::cell_grid_fit_changed`] and
    /// [`crate::Setup::node_geometry_changed`] rebuild is in the view.
    /// A wake that `app` asked for is not taken yet.
    ///
    /// # Panics
    ///
    /// When the size is not positive, or when the view or a frame of it is
    /// refused.
    #[track_caller]
    pub fn open(width: f32, height: f32, app: impl FnOnce(TestWake) -> WeaveApp) -> Self {
        assert!(
            width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0,
            "the size {width} by {height} is not a window"
        );
        let (wake, wakes) = TestWake::new();
        let mut runtime = match Runtime::new(app(wake.clone())) {
            Ok(runtime) => runtime,
            Err(error) => panic!("the first view is refused: {error}"),
        };
        let frame = match runtime.render_extended(width, height, &mut Cell8x16) {
            Ok(frame) => frame,
            Err(error) => panic!("the first frame is refused: {error}"),
        };
        let mut harness = Self {
            runtime,
            wake,
            wakes,
            size: (width, height),
            frame,
        };
        harness.draw_the_rest();
        harness
    }

    /// The runtime, for reads such as `dom` and `input_snapshot`.
    pub fn runtime(&self) -> &Runtime<WeaveApp> {
        &self.runtime
    }

    /// The runtime, for `key`, `shortcut`, `dispatch`, `activate` and the rest.
    pub fn runtime_mut(&mut self) -> &mut Runtime<WeaveApp> {
        &mut self.runtime
    }

    /// Routes one key press in the order of the native host, wrapping
    /// `Runtime::key_stroke`.
    ///
    /// Pass `ascii` when testing a Control, Command, or Option-as-Meta chord
    /// whose logical key is non-ASCII or unidentified, supplying the
    /// corresponding character on an ASCII-capable layout.
    ///
    /// # Panics
    ///
    /// When the view after handling the key press is refused.
    #[track_caller]
    pub fn key_stroke(&mut self, stroke: &KeyStroke, ascii: Option<&str>) -> KeyOutcome {
        match self
            .runtime
            .key_stroke(stroke, || ascii.map(|text| Key::Character(text.to_owned())))
        {
            Ok(outcome) => outcome,
            Err(error) => panic!("the view after a key stroke is refused: {error}"),
        }
    }

    /// Draws a frame, and more while the runtime asks for one, as the host
    /// does. It keeps the last one. It stops after 8 frames, so an animation
    /// that does not end does not hold the test.
    ///
    /// # Panics
    ///
    /// When a frame is refused.
    #[track_caller]
    pub fn draw(&mut self) {
        self.draw_one();
        self.draw_the_rest();
    }

    /// Changes the window size to `width` by `height`, reports it through
    /// `Runtime::set_viewport`, and draws frames until settled.
    ///
    /// # Panics
    ///
    /// When the size is not positive, or when the view or a frame after the
    /// resize is refused.
    #[track_caller]
    pub fn resize(&mut self, width: f32, height: f32) {
        assert!(
            width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0,
            "the size {width} by {height} is not a window"
        );
        self.size = (width, height);
        if let Err(error) = self.runtime.set_viewport(width, height) {
            panic!("the view after a resize is refused: {error}");
        }
        self.draw();
    }

    /// Sets the clock of the runtime to `now_ms` with `Runtime::set_time`,
    /// draws exactly one frame, and returns true when the runtime asks for
    /// another. Use it to drive an animation. The runtime ignores a time that
    /// is earlier than the one before.
    ///
    /// [`Harness::open`] and [`Harness::draw`] also draw frames, so they also
    /// call the hook of [`crate::Setup::animation_frame`].
    ///
    /// # Panics
    ///
    /// When the frame is refused.
    #[track_caller]
    pub fn step(&mut self, now_ms: f64) -> bool {
        self.runtime.set_time(now_ms);
        self.draw_one();
        self.runtime.needs_frame()
    }

    /// The last frame that was drawn.
    pub fn frame(&self) -> &ExtendedDisplayList {
        &self.frame
    }

    #[track_caller]
    fn draw_one(&mut self) {
        let (width, height) = self.size;
        self.frame = match self.runtime.render_extended(width, height, &mut Cell8x16) {
            Ok(frame) => frame,
            Err(error) => panic!("the frame is refused: {error}"),
        };
    }

    #[track_caller]
    fn draw_the_rest(&mut self) {
        for _ in 1..MOST_FRAMES {
            if !self.runtime.needs_frame() {
                return;
            }
            self.draw_one();
        }
    }

    /// Waits up to `timeout` for a wake. When one comes, runs
    /// `Runtime::wake` once for all the wakes so far, draws, and returns true.
    /// Returns false when none comes.
    ///
    /// # Panics
    ///
    /// When the view or a frame of it is refused.
    #[track_caller]
    pub fn take_wake(&mut self, timeout: Duration) -> bool {
        if self.wakes.recv_timeout(timeout).is_err() {
            return false;
        }
        self.run_wake();
        true
    }

    #[track_caller]
    fn run_wake(&mut self) {
        self.wake.acknowledge();
        if let Err(error) = self.runtime.wake() {
            panic!("the view after a wake is refused: {error}");
        }
        self.draw();
    }

    /// Lets the time of the timers, loads and writes of the app pass. It first
    /// takes the wakes that wait. Then it goes from one due time to the next, and
    /// wakes and draws the app at each, also for a wake that a timer causes. A
    /// timer that a timer sets runs too when it is due in that time.
    ///
    /// Use this and not `TestClock::advance`: that one runs the timers, but the
    /// view, the title and [`crate::Setup::after_change`] do not follow.
    ///
    /// The clock is the `weave_async::testing::TestClock` that was installed
    /// when the app was made. It moves for each app that uses it, but only this
    /// one is drawn. The clock of [`Harness::step`] is another one.
    ///
    /// # Panics
    ///
    /// Without a `TestClock`, when the view or a frame of it is refused, and
    /// when a timer of zero or a future starts again without an end. A panic of
    /// a timer or a future comes out here too.
    #[track_caller]
    pub fn advance(&mut self, by: Duration) {
        let Some(clock) = self.runtime.app().clock().cloned() else {
            panic!(
                "`Harness::advance` needs a `TestClock`: install one before the app is made, \
                 and keep it"
            );
        };
        let end = clock.now().saturating_add(by);
        loop {
            for wakes in 0.. {
                let due = clock.is_due();
                if wakes == MOST_WAKES {
                    assert!(
                        !due,
                        "the app woke {MOST_WAKES} times at one time: a timer of zero or a \
                         future starts again without an end"
                    );
                    // A thread or a receiver sends all the time: time goes on.
                    break;
                }
                let woken = self.wakes.try_recv().is_ok();
                if !due && !woken {
                    break;
                }
                self.run_wake();
            }
            let Some(due) = clock.next_due().filter(|due| *due <= end) else {
                break;
            };
            clock.set(due);
        }
        clock.set(end);
    }

    /// Takes wakes until `done` holds. It asks `done` first, and then after
    /// each wake, so `done` can hold with no wake at all.
    ///
    /// `what` says what the test waits for, in the message of the panic.
    ///
    /// # Panics
    ///
    /// When `done` does not hold in `timeout`. The message has `what` and the
    /// texts in the view.
    #[track_caller]
    pub fn wait(&mut self, what: &str, timeout: Duration, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + timeout;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            // Wakes that never stop must not hold the test after the deadline.
            if left.is_zero() || !self.take_wake(left) {
                panic!(
                    "no {what} in {timeout:?}; the texts in the view:\n{}",
                    self.texts()
                );
            }
        }
    }

    /// Takes wakes until none has come for `quiet`.
    ///
    /// # Panics
    ///
    /// When wakes still come after `limit`.
    #[track_caller]
    pub fn settle(&mut self, quiet: Duration, limit: Duration) {
        let deadline = Instant::now() + limit;
        while self.take_wake(quiet) {
            assert!(
                Instant::now() < deadline,
                "the wakes did not stop in {limit:?}"
            );
        }
    }

    /// Asserts that no wake comes for `span`.
    ///
    /// # Panics
    ///
    /// When a wake comes. `why` says why none was expected.
    #[track_caller]
    pub fn assert_quiet(&mut self, span: Duration, why: &str) {
        assert!(!self.take_wake(span), "a wake came: {why}");
    }

    fn texts(&self) -> String {
        let nodes = self.runtime.snapshot().dom.nodes;
        let mut texts = String::new();
        for node in &nodes {
            let name = node.name();
            if !name.is_empty() {
                texts.push_str(name);
                texts.push('\n');
            }
            if let Some(value) = node.text_value().filter(|value| *value != name) {
                texts.push_str(value);
                texts.push('\n');
            }
        }
        texts
    }
}
