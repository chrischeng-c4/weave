//! The hook on each animation frame.

use std::cell::Cell;
use std::rc::Rc;

use surface_app::{AnimationUpdate, Application, Runtime};
use weave_desktop::testing::Harness;
use weave_desktop::{WeaveApp, action};
use weave_reactive::{effect, signal};

use crate::{Count, button, label, shown, window};

const fn update(rebuild: bool, request_next: bool) -> AnimationUpdate {
    AnimationUpdate {
        rebuild,
        request_next,
    }
}

#[test]
fn each_stepped_frame_changes_the_signal_and_rebuilds_the_view() {
    let builds = Count::default();
    let built = builds.clone();
    let times: Rc<Cell<f64>> = Rc::default();
    let seen = times.clone();
    let mut harness = Harness::open(800.0, 600.0, |_| {
        WeaveApp::new(
            || {},
            move |cx| {
                let (frames, set_frames) = signal(0);
                cx.animation_frame(move |frame| {
                    let Some(now) = frame.now_ms else {
                        return update(false, false);
                    };
                    seen.set(now);
                    set_frames.update(|n| *n += 1);
                    update(true, false)
                });
                move || {
                    built.add();
                    window([label(format!("{}", frames.get()))])
                }
            },
        )
    });
    let before = builds.get();

    assert!(!harness.step(16.0));
    assert_eq!(shown(harness.runtime()), "1");
    assert_eq!(times.get(), 16.0);

    assert!(!harness.step(32.0));
    assert_eq!(shown(harness.runtime()), "2");
    assert_eq!(times.get(), 32.0);
    assert_eq!(builds.get(), before + 2);
}

#[test]
fn frames_continue_while_the_hook_asks_and_stop_when_it_stops() {
    let calls = Count::default();
    let called = calls.clone();
    let mut harness = Harness::open(800.0, 600.0, |_| {
        WeaveApp::new(
            || {},
            move |cx| {
                let (left, set_left) = signal(0);
                cx.animation_frame(move |_| {
                    called.add();
                    let more = left.get() > 0;
                    if more {
                        set_left.update(|n| *n -= 1);
                    }
                    update(more, left.get() > 0)
                });
                move || window([button("start", action(move || set_left.set(3)))])
            },
        )
    });
    assert!(!harness.runtime().needs_frame());
    harness.runtime_mut().activate("start").unwrap();
    let before = calls.get();

    assert!(harness.step(16.0), "two steps are left");
    assert!(harness.step(32.0), "one step is left");
    assert!(!harness.step(48.0), "the motion ended");
    assert_eq!(calls.get(), before + 3);

    harness.draw();
    assert_eq!(calls.get(), before + 4, "one draw, and no more frames");
}

#[test]
fn an_app_without_the_hook_asks_for_no_frame() {
    let builds = Count::default();
    let built = builds.clone();
    let changes = Count::default();
    let changed = changes.clone();
    let mut harness = Harness::open(800.0, 600.0, |_| {
        WeaveApp::new(
            || {},
            move |cx| {
                cx.after_change(move || changed.add());
                move || {
                    built.add();
                    window([])
                }
            },
        )
    });
    let before = builds.get();
    assert!(!harness.runtime().needs_frame());

    assert!(!harness.step(16.0));

    assert_eq!(builds.get(), before);
    assert_eq!(changes.get(), 0);
}

#[test]
fn a_write_in_the_hook_runs_effects_once_per_frame() {
    let runs = Count::default();
    let ran = runs.clone();
    let mut harness = Harness::open(800.0, 600.0, |_| {
        WeaveApp::new(
            || {},
            move |cx| {
                let (a, set_a) = signal(0);
                let (b, set_b) = signal(0);
                effect(move || {
                    a.get();
                    b.get();
                    ran.add();
                });
                cx.animation_frame(move |_| {
                    set_a.update(|n| *n += 1);
                    set_b.update(|n| *n += 1);
                    update(false, false)
                });
                || window([])
            },
        )
    });
    let before = runs.get();

    harness.step(16.0);

    assert_eq!(runs.get(), before + 1);
}

#[test]
fn the_hook_refreshes_the_title_when_it_rebuilds_and_skips_after_change() {
    let changes = Count::default();
    let changed = changes.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (name, set_name) = signal("Start");
            cx.title_from(move || name.get().to_owned());
            cx.after_change(move || changed.add());
            cx.animation_frame(move |frame| {
                if frame.now_ms.is_none() {
                    return update(false, false);
                }
                set_name.set("Moving");
                update(true, false)
            });
            || window([])
        },
    );
    assert_eq!(app.title(), "Start");
    let mut runtime = Runtime::new(app).unwrap();

    runtime.set_time(16.0);
    draw(&mut runtime);

    assert_eq!(runtime.app().title(), "Moving");
    assert_eq!(changes.get(), 0);
}

fn draw(runtime: &mut Runtime<WeaveApp>) {
    struct Metrics;
    impl surface::TextMeasurer for Metrics {
        fn measure(&mut self, text: &str, _: f32, _: Option<f32>) -> (f32, f32) {
            (text.len() as f32 * 8.0, 16.0)
        }
    }
    runtime.render(800.0, 600.0, &mut Metrics).unwrap();
}
