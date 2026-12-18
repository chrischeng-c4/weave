//! The queue, the hook after a change, and the hooks of the window.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::thread;

use surface::{
    CellGridFit, CellMetrics, Color, ExtendedPaintOp, Length, Node, Role, Style, TextMeasurer,
};
use surface_app::{
    Appearance, Application, CloseDecision, DisplayContrast, Event, Key, KeyPress, Modifiers,
    Queue, Runtime, Shortcut, View,
};
use weave_desktop::{Action, Notifier, Sender, WeaveApp, action};
use weave_reactive::{ReadSignal, on_cleanup, signal};

use crate::{Count, button, label, shown, window};

/// What happened, in order.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<&'static str>>>);

impl Log {
    fn add(&self, entry: &'static str) {
        self.0.borrow_mut().push(entry);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.0.borrow_mut())
    }

    fn action(&self, entry: &'static str) -> Action {
        let log = self.clone();
        action(move || log.add(entry))
    }
}

fn press(key: Key) -> KeyPress {
    KeyPress::new(key, Modifiers::default())
}

#[test]
fn an_app_with_no_hooks_has_the_defaults_of_surface() {
    let builds = Count::default();
    let built = builds.clone();
    let app = WeaveApp::new(
        || {},
        move |_| {
            move || {
                built.add();
                window([])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert_eq!(runtime.app().title(), "Weave");
    assert!(runtime.app().shortcuts().is_empty());
    assert!(!runtime.shortcut(&press(Key::Enter)).unwrap());
    runtime.set_viewport(800.0, 600.0).unwrap();
    assert_eq!(builds.get(), 1, "a new size builds nothing");
    assert!(runtime.request_close().unwrap());
}

#[test]
fn the_queue_comes_before_the_first_view_and_runs_posted_actions() {
    let log = Log::default();
    let slot: Rc<OnceCell<Queue<Action>>> = Rc::default();
    let (in_attach, in_view, keep) = (log.clone(), log.clone(), slot.clone());
    let app = WeaveApp::new(
        || {},
        move |cx| {
            cx.attach_queue(move |queue| {
                in_attach.add("attach");
                let _ = keep.set(queue);
            });
            move || {
                in_view.add("view");
                window([])
            }
        },
    );
    assert!(slot.get().is_none(), "Surface gives it, not `new`");
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(log.take(), ["attach", "view"]);

    slot.get().expect("attached").post(log.action("posted"));
    runtime.wake().unwrap();

    assert_eq!(log.take(), ["posted", "view"]);
}

#[test]
fn the_hook_after_a_change_runs_between_the_change_and_the_view() {
    let log = Log::default();
    let mut sender = None;
    let slot: Rc<OnceCell<Queue<Action>>> = Rc::default();
    let (kept, keep) = (log.clone(), slot.clone());
    let app = WeaveApp::new(
        || {},
        |cx| {
            let received = kept.clone();
            sender = Some(cx.sender(move |(): ()| received.add("receive")));
            let after = kept.clone();
            cx.after_change(move || after.add("after"));
            cx.attach_queue(move |queue| {
                let _ = keep.set(queue);
            });
            let pressed = kept.clone();
            move || {
                kept.add("view");
                window([button("press", pressed.action("action"))])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(log.take(), ["view"], "the first view follows no change");

    runtime.activate("press").unwrap();
    assert_eq!(log.take(), ["action", "after", "view"]);

    sender.expect("setup ran").send(());
    let queue = slot.get().expect("attached");
    queue.post(log.action("first"));
    queue.post(log.action("second"));
    runtime.wake().unwrap();
    assert_eq!(
        log.take(),
        [
            "receive", "after", "first", "after", "second", "after", "view"
        ]
    );
}

#[test]
fn the_view_shows_what_the_hook_after_a_change_writes() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (count, set_count) = signal(0);
            let (double, set_double) = signal(0);
            cx.after_change(move || set_double.set(count.get_untracked() * 2));
            move || {
                window([
                    label(format!("{} {}", count.get(), double.get())),
                    button("add", action(move || set_count.update(|n| *n += 1))),
                ])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    runtime.activate("add").unwrap();

    assert_eq!(shown(&runtime), "1 2");
}

#[test]
fn a_viewport_change_builds_only_when_the_hook_says_so() {
    let builds = Count::default();
    let built = builds.clone();
    let calls = Count::default();
    let called = calls.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (width, set_width) = signal(0.0);
            cx.viewport_changed(move |next, _| {
                called.add();
                set_width.set(next);
                next < 500.0
            });
            move || {
                built.add();
                window([label(format!("{}", width.get()))])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert!(!runtime.set_viewport(800.0, 600.0).unwrap());
    assert_eq!((calls.get(), builds.get()), (1, 1));
    assert_eq!(shown(&runtime), "0");

    assert!(runtime.set_viewport(400.0, 600.0).unwrap());
    assert_eq!((calls.get(), builds.get()), (2, 2));
    assert_eq!(shown(&runtime), "400");

    assert!(!runtime.set_viewport(400.0, 600.0).unwrap());
    assert_eq!(calls.get(), 2, "the same size is not reported again");
}

#[test]
fn a_refused_close_keeps_the_window_until_the_app_closes_it() {
    let slot: Rc<OnceCell<Queue<Action>>> = Rc::default();
    let keep = slot.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (asked, set_asked) = signal(0);
            cx.attach_queue(move |queue| {
                let _ = keep.set(queue);
            });
            cx.close_requested(move || {
                set_asked.update(|n| *n += 1);
                CloseDecision::Cancel
            });
            move || window([label(asked.get().to_string())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert!(!runtime.request_close().unwrap());
    assert_eq!(shown(&runtime), "1", "the hook can show a question");

    slot.get().expect("attached").close();
    assert!(runtime.take_close());
}

#[test]
fn shortcuts_follow_the_state() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (second, set_second) = signal(false);
            let (text, set_text) = signal("none");
            cx.shortcuts(move || {
                let next = if second.get() { "second" } else { "first" };
                vec![Shortcut::new(
                    Key::ArrowDown,
                    Modifiers::default(),
                    action(move || set_text.set(next)),
                )]
            });
            move || {
                window([
                    label(text.get().to_owned()),
                    button("switch", action(move || set_second.set(true))),
                ])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert!(runtime.shortcut(&press(Key::ArrowDown)).unwrap());
    assert_eq!(shown(&runtime), "first");
    runtime.activate("switch").unwrap();
    assert!(runtime.shortcut(&press(Key::ArrowDown)).unwrap());

    assert_eq!(shown(&runtime), "second");
}

/// Reads a signal when it is dropped, as a captured value of a hook can do.
struct ReadsAtDrop {
    signal: ReadSignal<u32>,
    read: Rc<Cell<u32>>,
}

impl Drop for ReadsAtDrop {
    fn drop(&mut self) {
        self.read.set(self.read.get() + self.signal.get_untracked());
    }
}

#[test]
fn the_hooks_are_dropped_with_the_app_while_the_signals_live() {
    let held = Rc::new(());
    let read = Rc::new(Cell::new(0));
    let cleaned = Count::default();
    let (token, reads, clean) = (held.clone(), read.clone(), cleaned.clone());
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (one, _) = signal(1);
            on_cleanup(move || clean.add());
            let guard = || {
                (
                    token.clone(),
                    ReadsAtDrop {
                        signal: one,
                        read: reads.clone(),
                    },
                )
            };
            let held = guard();
            cx.title_from(move || {
                let _ = &held;
                String::new()
            });
            let held = guard();
            cx.attach_queue(move |_| {
                let _ = &held;
            });
            let held = guard();
            cx.after_change(move || {
                let _ = &held;
            });
            let held = guard();
            cx.viewport_changed(move |_, _| {
                let _ = &held;
                false
            });
            let held = guard();
            cx.close_requested(move || {
                let _ = &held;
                CloseDecision::Allow
            });
            let held = guard();
            cx.shortcuts(move || {
                let _ = &held;
                Vec::new()
            });
            let held = guard();
            cx.notifier(move || {
                let _ = &held;
            });
            let held = guard();
            cx.latest(move |_: u32| {
                let _ = &held;
            });
            let held = guard();
            cx.on_appearance_changed(move |_| {
                let _ = &held;
                false
            });
            let held = guard();
            cx.on_display_contrast_changed(move |_| {
                let _ = &held;
                false
            });
            let held = guard();
            cx.text_scale_from(move || {
                let _ = &held;
                1.0
            });
            let held = guard();
            cx.on_cancel_transient(move || {
                let _ = &held;
                false
            });
            let held = guard();
            cx.node_geometry_changed(["box"], move |_, _| {
                let _ = &held;
                false
            });
            drop(token);
            || window([])
        },
    );
    let runtime = Runtime::new(app).unwrap();
    assert_eq!(read.get(), 1, "the queue function ran and is gone");

    drop(runtime);

    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(read.get(), 13);
    assert_eq!(cleaned.get(), 1);
}

#[test]
fn wake_on_redraw_is_off_by_default() {
    let app = WeaveApp::new(|| {}, |_| || window([]));

    assert!(!app.wake_on_redraw());
}

#[test]
fn wake_on_redraw_is_on_after_the_call() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            cx.wake_on_redraw();
            || window([])
        },
    );

    assert!(app.wake_on_redraw());
}

#[test]
fn with_wake_on_redraw_a_sent_value_and_a_notice_still_arrive() {
    let mut sender = None;
    let mut notifier = None;
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (count, set_count) = signal(0u32);
            let (notices, set_notices) = signal(0u32);
            sender = Some(cx.sender(move |value: u32| set_count.set(value)));
            notifier = Some(cx.notifier(move || set_notices.update(|n| *n += 1)));
            cx.wake_on_redraw();
            move || window([label(format!("{} {}", count.get(), notices.get()))])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(shown(&runtime), "0 0");
    let sender: Sender<u32> = sender.expect("setup ran");
    let notifier: Notifier = notifier.expect("setup ran");

    thread::spawn(move || {
        assert!(sender.send(7));
        assert!(notifier.notify());
    })
    .join()
    .unwrap();
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "7 1");
}

#[test]
fn a_refused_view_does_not_report_the_same_size_again() {
    let calls = Count::default();
    let called = calls.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (narrow, set_narrow) = signal(false);
            cx.viewport_changed(move |width, _| {
                called.add();
                set_narrow.set(width < 500.0);
                true
            });
            move || {
                let mut children = vec![button("one", action(|| {}))];
                if narrow.get() {
                    children.push(button("one", action(|| {})));
                }
                window(children)
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    assert!(
        runtime.set_viewport(400.0, 600.0).is_err(),
        "a duplicate ID"
    );
    assert!(
        runtime.set_viewport(400.0, 600.0).is_err(),
        "it tries again"
    );

    assert_eq!(calls.get(), 1);
}

/// A measurer with the cell of `surface-app`'s own tests: 10 by 25 points.
struct Metrics;

impl TextMeasurer for Metrics {
    fn measure(&mut self, text: &str, size: f32, _: Option<f32>) -> (f32, f32) {
        (text.len() as f32 * size / 2., size * 1.25)
    }
}

/// A window with a character grid of `columns` by `rows` that fills it.
fn terminal(columns: u32, rows: u32) -> View<Action> {
    let cell = surface::Cell::new('x', Color::rgb(255, 255, 255), Color::rgb(0, 0, 0));
    let grid = surface::CellGrid::new(columns, rows, vec![cell; (columns * rows) as usize])
        .unwrap()
        .font_size(20.)
        .line_height(25.);
    let node = Node::new(Role::Group, "Terminal")
        .id("terminal")
        .cell_grid(grid)
        .styled(
            Style::column()
                .width(Length::Percent(1.))
                .height(Length::Percent(1.)),
        );
    View::new(Node::new(Role::Window, "Window").styled(Style::column()))
        .children(vec![View::new(node)])
}

/// The columns and rows of the grid that the last render painted.
fn painted_grid(list: &surface::ExtendedDisplayList) -> (u32, u32) {
    list.ops()
        .iter()
        .find_map(|op| match op {
            ExtendedPaintOp::CellGrid(paint) => Some((paint.grid().columns(), paint.grid().rows())),
            _ => None,
        })
        .expect("the grid is painted")
}

fn fit(columns: u32, rows: u32) -> CellGridFit {
    CellGridFit {
        columns,
        rows,
        cell: CellMetrics {
            width: 10.,
            height: 25.,
        },
    }
}

#[test]
fn without_the_cell_grid_hook_the_app_says_no() {
    let mut app = WeaveApp::new(|| {}, |_| || window([]));

    assert!(!app.cell_grid_fit_changed("terminal", fit(80, 20)));
}

#[test]
fn the_first_frame_gives_the_hook_the_id_columns_and_rows() {
    let calls: Rc<RefCell<Vec<(String, u32, u32)>>> = Rc::default();
    let seen = Rc::clone(&calls);
    let app = WeaveApp::new(
        || {},
        move |cx| {
            cx.cell_grid_fit_changed(move |id, fit| {
                seen.borrow_mut()
                    .push((id.to_owned(), fit.columns, fit.rows));
                false
            });
            || terminal(1, 1)
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert!(calls.borrow().is_empty(), "no layout has run yet");

    let first = runtime.render_extended(800., 500., &mut Metrics).unwrap();

    assert_eq!(
        painted_grid(&first),
        (1, 1),
        "the view cannot know the size"
    );
    assert_eq!(*calls.borrow(), [("terminal".to_owned(), 80, 20)]);
}

#[test]
fn a_changed_size_calls_the_hook_again_and_an_unchanged_one_does_not() {
    let calls: Rc<RefCell<Vec<(String, u32, u32)>>> = Rc::default();
    let seen = Rc::clone(&calls);
    let app = WeaveApp::new(
        || {},
        move |cx| {
            cx.cell_grid_fit_changed(move |id, fit| {
                seen.borrow_mut()
                    .push((id.to_owned(), fit.columns, fit.rows));
                false
            });
            || terminal(1, 1)
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    runtime.render_extended(800., 500., &mut Metrics).unwrap();
    assert_eq!(calls.borrow().len(), 1);
    runtime.render_extended(800., 500., &mut Metrics).unwrap();
    assert_eq!(
        calls.borrow().len(),
        1,
        "the same fit is not reported again"
    );

    runtime.render_extended(405., 260., &mut Metrics).unwrap();
    assert_eq!(calls.borrow().len(), 2);
    assert_eq!(calls.borrow()[1], ("terminal".to_owned(), 40, 10));
}

#[test]
fn a_fit_that_writes_a_signal_gives_a_new_view_before_the_next_frame() {
    let calls = Count::default();
    let called = calls.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (columns, set_columns) = signal(1u32);
            cx.cell_grid_fit_changed(move |_, fit| {
                called.add();
                set_columns.set(fit.columns);
                true
            });
            move || terminal(columns.get(), 1)
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    let first = runtime.render_extended(800., 500., &mut Metrics).unwrap();
    assert_eq!(painted_grid(&first), (1, 1));
    assert!(
        runtime.needs_frame(),
        "the view is built again before the next frame"
    );

    let second = runtime.render_extended(800., 500., &mut Metrics).unwrap();
    assert_eq!(painted_grid(&second), (80, 1));
    assert_eq!(calls.get(), 1, "the fit did not change, so no second call");
}

#[test]
fn appearance_changed_hook_forwards_and_rebuilds_when_requested() {
    let builds = Count::default();
    let built = builds.clone();
    let app = WeaveApp::new(
        || {},
        move |cx| {
            let (theme, set_theme) = signal("unset");
            cx.title_from(move || theme.get().to_owned());
            cx.on_appearance_changed(move |appearance| match appearance {
                Appearance::Dark => {
                    set_theme.set("dark");
                    true
                }
                Appearance::Light => {
                    set_theme.set("light");
                    false
                }
                _ => false,
            });
            move || {
                built.add();
                window([label(theme.get().to_owned())])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!((builds.get(), shown(&runtime)), (1, "unset"));

    assert!(!runtime.appearance_changed(Appearance::Light).unwrap());
    assert_eq!(
        builds.get(),
        1,
        "hook returned false so view did not rebuild"
    );
    assert_eq!(runtime.app().title(), "light");

    assert!(runtime.appearance_changed(Appearance::Dark).unwrap());
    assert_eq!(builds.get(), 2);
    assert_eq!(shown(&runtime), "dark");
    assert_eq!(runtime.app().title(), "dark");
}

#[test]
fn display_contrast_changed_hook_forwards_and_rebuilds() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (contrast, set_contrast) = signal(DisplayContrast::Normal);
            cx.title_from(move || format!("{:?}", contrast.get()));
            cx.on_display_contrast_changed(move |next| {
                set_contrast.set(next);
                true
            });
            move || window([label(format!("{:?}", contrast.get()))])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(shown(&runtime), "Normal");

    assert!(
        runtime
            .set_display_contrast(DisplayContrast::Increased)
            .unwrap()
    );
    assert_eq!(shown(&runtime), "Increased");
    assert_eq!(runtime.app().title(), "Increased");
}

#[test]
fn text_scale_from_hook_tracks_signal() {
    let default_app = WeaveApp::new(|| {}, |_| || window([]));
    assert_eq!(default_app.text_scale(), 1.0);

    let app = WeaveApp::new(
        || {},
        |cx| {
            let (scale, set_scale) = signal(1.25f32);
            cx.text_scale_from(move || scale.get());
            move || window([button("zoom", action(move || set_scale.set(1.5)))])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(runtime.app().text_scale(), 1.25);

    runtime.activate("zoom").unwrap();
    assert_eq!(runtime.app().text_scale(), 1.5);
}

#[test]
fn cancel_transient_hook_handles_escape_outside_modal() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (open, set_open) = signal(true);
            cx.title_from(move || if open.get() { "open" } else { "closed" }.to_owned());
            cx.on_cancel_transient(move || {
                if open.get_untracked() {
                    set_open.set(false);
                    true
                } else {
                    false
                }
            });
            move || window([label(if open.get() { "open" } else { "closed" }.to_owned())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(shown(&runtime), "open");

    runtime.dispatch(Event::Cancel).unwrap();
    assert_eq!(shown(&runtime), "closed");
    assert_eq!(runtime.app().title(), "closed");
}

#[test]
fn no_op_wake_skips_title_refresh_when_nothing_was_delivered() {
    let title_calls = Count::default();
    let called = title_calls.clone();
    let (app, sender) = WeaveApp::with_state(
        || {},
        move |cx| {
            let (value, set_value) = signal(0u32);
            let sender = cx.sender(move |v: u32| set_value.set(v));
            cx.title_from(move || {
                called.add();
                value.get().to_string()
            });
            (sender, move || window([label(value.get().to_string())]))
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let after_init = title_calls.get();

    // Bare wake with no pending messages and no `after_change` hook skips title refresh.
    runtime.wake().unwrap();
    assert_eq!(title_calls.get(), after_init);

    // Sending a value refreshes the title on wake.
    assert!(sender.send(9));
    runtime.wake().unwrap();
    assert_eq!(title_calls.get(), after_init + 1);
    assert_eq!(runtime.app().title(), "9");
}

#[test]
fn unregistered_window_hooks_leave_the_title_and_view_unchanged() {
    let mut app = WeaveApp::new(
        || {},
        |cx| {
            cx.title("Default");
            || window([])
        },
    );
    assert!(!app.appearance_changed(Appearance::Dark));
    assert!(!app.display_contrast_changed(DisplayContrast::Increased));
    assert!(!app.cancel_transient());
    assert_eq!(app.title(), "Default");
}
