//! The harness of `weave_desktop::testing`.

use std::thread;
use std::time::Duration;

use surface::{CellGrid, Color, Length, Node, Role, Style};
use surface_app::{Event, Key, KeyOutcome, KeyStroke, Modifiers, Shortcut, View};
use weave_desktop::testing::{Harness, TestWake};
use weave_desktop::{Action, Notifier, Sender, WeaveApp, action};
use weave_reactive::signal;

use crate::{Count, button, label, shown, window};

/// Long enough for a slow machine. A test that passes does not wait this long.
const PATIENCE: Duration = Duration::from_secs(30);

/// Short, so that a quiet harness costs little.
const QUIET: Duration = Duration::from_millis(50);

/// An app that shows the sum of what is sent to it, and counts its changes.
fn sums(wake: TestWake, sender: &mut Option<Sender<u32>>, changes: &Count) -> WeaveApp {
    let changed = changes.clone();
    WeaveApp::new(
        move || wake.wake(),
        |cx| {
            let (total, set_total) = signal(0);
            *sender = Some(cx.sender(move |value: u32| set_total.update(|n| *n += value)));
            cx.after_change(move || changed.add());
            move || window([label(total.get().to_string())])
        },
    )
}

#[test]
fn a_value_sent_from_a_thread_arrives() {
    let mut sender = None;
    let changes = Count::default();
    let mut harness = Harness::open(400.0, 300.0, |wake| sums(wake, &mut sender, &changes));
    let sender = sender.expect("setup ran");

    let thread = thread::spawn(move || sender.send(7));
    harness.wait("the value", PATIENCE, |harness| {
        shown(harness.runtime()) == "7"
    });

    assert!(thread.join().unwrap());
}

#[test]
fn many_wakes_before_one_take_change_once() {
    let mut sender = None;
    let changes = Count::default();
    let mut harness = Harness::open(400.0, 300.0, |wake| sums(wake, &mut sender, &changes));
    let sender = sender.expect("setup ran");

    thread::spawn(move || (1..=3).for_each(|value| assert!(sender.send(value))))
        .join()
        .unwrap();
    assert!(harness.take_wake(PATIENCE));

    assert_eq!(shown(harness.runtime()), "6");
    assert_eq!(changes.get(), 1);
    harness.assert_quiet(QUIET, "the three wakes were taken as one");
}

#[test]
fn a_condition_that_holds_returns_without_a_wake() {
    let changes = Count::default();
    let mut harness = Harness::open(400.0, 300.0, |wake| sums(wake, &mut None, &changes));

    harness.wait("the first view", Duration::ZERO, |harness| {
        shown(harness.runtime()) == "0"
    });

    assert_eq!(changes.get(), 0);
}

#[test]
#[should_panic(expected = "no answer in 50ms; the texts in the view:\nTest\n0")]
fn a_timeout_panics_with_the_description_and_the_texts() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        sums(wake, &mut None, &Count::default())
    });

    harness.wait("answer", QUIET, |_| false);
}

#[test]
#[should_panic(expected = "no end in 50ms")]
fn wakes_that_do_not_stop_still_time_out() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        let again = wake.clone();
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                cx.after_change(move || again.wake());
                again_now(cx);
                || window([])
            },
        )
    });

    harness.wait("end", QUIET, |_| false);
}

/// Asks for the first wake of an app.
fn again_now(cx: &mut weave_desktop::Setup) {
    let notifier = cx.notifier(|| {});
    assert!(notifier.notify());
}

#[test]
#[should_panic(expected = "the wakes did not stop")]
fn settle_has_an_upper_limit() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        let again = wake.clone();
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                cx.after_change(move || again.wake());
                again_now(cx);
                || window([])
            },
        )
    });

    harness.settle(QUIET, QUIET);
}

#[test]
fn settle_takes_every_wake_and_then_it_is_quiet() {
    let changes = Count::default();
    let changed = changes.clone();
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        let again = wake.clone();
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                // Each change asks for one more wake, so the next one comes
                // only after the one before it was taken.
                cx.after_change(move || {
                    changed.add();
                    if changed.get() < 3 {
                        again.wake();
                    }
                });
                again_now(cx);
                || window([])
            },
        )
    });

    harness.settle(QUIET, PATIENCE);

    assert_eq!(changes.get(), 3);
    harness.assert_quiet(QUIET, "settle took every wake");
}

#[test]
#[should_panic(expected = "a wake came: nothing was sent")]
fn the_quiet_assertion_sees_a_wake() {
    let mut sender = None;
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        sums(wake, &mut sender, &Count::default())
    });
    assert!(sender.expect("setup ran").send(1));

    harness.assert_quiet(PATIENCE, "nothing was sent");
}

#[test]
fn an_app_with_wake_on_redraw_gets_its_wakes() {
    let mut notifier: Option<Notifier> = None;
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let (runs, set_runs) = signal(0);
                notifier = Some(cx.notifier(move || set_runs.update(|n| *n += 1)));
                cx.wake_on_redraw();
                move || window([label(runs.get().to_string())])
            },
        )
    });
    let notifier = notifier.expect("setup ran");

    thread::spawn(move || (0..3).for_each(|_| assert!(notifier.notify())))
        .join()
        .unwrap();
    assert!(harness.take_wake(PATIENCE));

    assert_eq!(shown(harness.runtime()), "1");
}

#[test]
fn a_text_field_gets_its_focus_back_when_the_window_is_active_again() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |_| {
                move || {
                    window([View::new(Node::new(Role::TextInput, "").id("field"))
                        .on_input(|_| action(|| {}))])
                }
            },
        )
    });
    harness
        .runtime_mut()
        .dispatch(Event::FocusNext { reverse: false })
        .unwrap();
    assert_eq!(harness.runtime().focused(), Some("field"));

    harness.runtime_mut().window_deactivated().unwrap();
    assert_eq!(
        harness.runtime().focused(),
        None,
        "the window lost the focus"
    );

    harness.runtime_mut().window_activated().unwrap();
    assert_eq!(harness.runtime().focused(), Some("field"));
}

#[test]
fn an_action_goes_through_the_runtime() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |_| {
                let (count, set_count) = signal(0);
                move || {
                    window([
                        label(count.get().to_string()),
                        button("add", action(move || set_count.update(|n| *n += 1))),
                    ])
                }
            },
        )
    });

    harness.runtime_mut().activate("add").unwrap();

    assert_eq!(shown(harness.runtime()), "1");
}

/// A grid that fills the window, and says its size.
fn grid(columns: u32, rows: u32) -> View<Action> {
    let cell = surface::Cell::new('x', Color::rgb(255, 255, 255), Color::rgb(0, 0, 0));
    let grid = CellGrid::new(columns, rows, vec![cell; (columns * rows) as usize])
        .unwrap()
        .font_size(10.0)
        .line_height(16.0);
    let node = Node::new(Role::Group, "Terminal")
        .id("terminal")
        .cell_grid(grid)
        .styled(
            Style::column()
                .width(Length::Percent(1.0))
                .height(Length::Percent(1.0)),
        );
    window([label(format!("{columns} by {rows}")), View::new(node)])
}

/// An app whose grid appears when `shown` is set, and then takes its fit.
fn late_grid(wake: TestWake, notifier: &mut Option<Notifier>) -> WeaveApp {
    WeaveApp::new(
        move || wake.wake(),
        |cx| {
            let (shown, set_shown) = signal(false);
            let (size, set_size) = signal((1, 1));
            *notifier = Some(cx.notifier(move || set_shown.set(true)));
            cx.cell_grid_fit_changed(move |_, fit| {
                set_size.set((fit.columns, fit.rows));
                true
            });
            move || {
                if shown.get() {
                    let (columns, rows) = size.get();
                    grid(columns, rows)
                } else {
                    window([button("show", action(move || set_shown.set(true)))])
                }
            }
        },
    )
}

#[test]
fn a_wake_that_shows_a_grid_draws_until_it_fits() {
    let mut notifier = None;
    let mut harness = Harness::open(400.0, 320.0, |wake| late_grid(wake, &mut notifier));
    assert!(notifier.expect("setup ran").notify());

    assert!(harness.take_wake(PATIENCE));

    assert_ne!(shown(harness.runtime()), "1 by 1");
    assert!(!harness.runtime().needs_frame());
}

#[test]
fn draw_after_an_action_draws_until_the_grid_fits() {
    let mut harness = Harness::open(400.0, 320.0, |wake| late_grid(wake, &mut None));
    harness.runtime_mut().activate("show").unwrap();
    assert_eq!(shown(harness.runtime()), "1 by 1", "no frame has run");

    harness.draw();

    assert_ne!(shown(harness.runtime()), "1 by 1");
    assert!(!harness.runtime().needs_frame());
}

#[test]
fn open_settles_what_the_size_and_the_grid_fit_rebuild() {
    let harness = Harness::open(400.0, 320.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let (size, set_size) = signal((1, 1));
                cx.cell_grid_fit_changed(move |_, fit| {
                    set_size.set((fit.columns, fit.rows));
                    true
                });
                move || {
                    let (columns, rows) = size.get();
                    grid(columns, rows)
                }
            },
        )
    });

    assert_ne!(shown(harness.runtime()), "1 by 1");
    assert!(!harness.runtime().needs_frame());
    assert!(!harness.frame().ops().is_empty());
}

#[test]
fn key_stroke_routes_key_handler_shortcuts_ascii_fallback_and_default_action() {
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let (status, set_status) = signal("idle");
                cx.shortcuts(move || {
                    vec![Shortcut::new(
                        Key::Character("k".into()),
                        Modifiers {
                            control: true,
                            ..Modifiers::default()
                        },
                        action(move || set_status.set("shortcut")),
                    )]
                });
                move || {
                    window([
                        label(status.get().to_owned()),
                        View::new(Node::new(Role::Button, "Focus").id("target")).on_key(
                            move |press| {
                                if press.key == Key::Character("j".into()) {
                                    Some(action(move || set_status.set("key-handler")))
                                } else {
                                    None
                                }
                            },
                        ),
                    ])
                }
            },
        )
    });

    harness
        .runtime_mut()
        .dispatch(Event::FocusNext { reverse: false })
        .unwrap();
    assert_eq!(harness.runtime().focused(), Some("target"));

    // 1. Focused node key handler consumes the stroke.
    let outcome = harness.key_stroke(
        &KeyStroke::new(Some(Key::Character("j".into())), Modifiers::default()),
        None,
    );
    assert!(matches!(outcome, KeyOutcome::Consumed));
    assert_eq!(shown(harness.runtime()), "key-handler");

    // 2. Non-ASCII Control chord uses the `ascii` fallback to match the shortcut.
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let outcome = harness.key_stroke(
        &KeyStroke::new(Some(Key::Character("ㄎ".into())), ctrl),
        Some("k"),
    );
    assert!(matches!(outcome, KeyOutcome::Consumed));
    assert_eq!(shown(harness.runtime()), "shortcut");

    // 3. Unhandled key returns the default dispatchable event.
    let outcome = harness.key_stroke(
        &KeyStroke::new(Some(Key::Enter), Modifiers::default()),
        None,
    );
    assert!(matches!(outcome, KeyOutcome::Dispatch(Event::Activate)));
}

fn assert_panics_with(expected: &str, run: impl FnOnce()) {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .expect_err("the harness must reject this operation");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .expect("a diagnostic message");
    assert!(message.contains(expected), "{message}");
}

#[test]
fn invalid_window_sizes_never_build_a_view_or_replace_the_last_frame() {
    let starts = std::cell::Cell::new(0);
    let open = |width, height| {
        Harness::open(width, height, |_| {
            starts.set(starts.get() + 1);
            WeaveApp::new(|| {}, |_| || window([label("stable".into())]))
        })
    };
    let mut harness = open(400., 300.);
    assert_eq!(starts.get(), 1);
    let first = harness.frame().clone();
    for (w, h) in [
        (f32::NAN, 100.),
        (100., f32::INFINITY),
        (0., 100.),
        (100., -1.),
    ] {
        assert_panics_with("is not a window", || {
            open(w, h);
        });
        assert_eq!(starts.get(), 1, "invalid sizes must fail before setup");
        assert_panics_with("is not a window", || harness.resize(w, h));
        harness.draw();
        assert_eq!(harness.frame(), &first);
    }
}

#[test]
fn a_rejected_resize_keeps_the_installed_dom_and_the_next_valid_size_recovers() {
    let mut harness = Harness::open(600., 400., |_| {
        WeaveApp::new(
            || {},
            |cx| {
                let (width, set_width) = signal(600.);
                cx.viewport_changed(move |w, _| {
                    set_width.set(w);
                    true
                });
                move || {
                    if width.get() < 500. {
                        window([label("duplicate".into()), label("duplicate".into())])
                    } else {
                        window([label(width.get().to_string())])
                    }
                }
            },
        )
    });
    let frame = harness.frame().clone();
    assert_panics_with("the view after a resize is refused", || {
        harness.resize(400., 400.)
    });
    assert_eq!(shown(harness.runtime()), "600");
    assert_eq!(harness.frame(), &frame);
    harness.resize(700., 400.);
    assert_eq!(shown(harness.runtime()), "700");
}

#[test]
fn a_refused_wake_does_not_hide_the_next_notification() {
    let mut send = None;
    let mut harness = Harness::open(400., 300., |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let (status, set_status) = signal("ready");
                send = Some(cx.sender(move |value| set_status.set(value)));
                move || {
                    let mut rows = vec![label(status.get().into())];
                    if status.get() == "invalid" {
                        rows.push(label("duplicate id".into()));
                    }
                    window(rows)
                }
            },
        )
    });
    let send = send.unwrap();
    assert!(send.send("invalid"));
    assert_panics_with("the view after a wake is refused", || {
        harness.take_wake(PATIENCE);
    });
    assert_eq!(shown(harness.runtime()), "ready");
    assert!(send.send("recovered"));
    assert!(harness.take_wake(PATIENCE));
    assert_eq!(shown(harness.runtime()), "recovered");
}

#[test]
fn timeout_reports_values_of_labelled_and_unlabelled_inputs() {
    let mut harness = Harness::open(400., 300., |_| {
        WeaveApp::new(
            || {},
            |_| {
                || {
                    window([
                        View::new(Node::new(Role::TextInput, "City").id("city").text("Taipei"))
                            .on_input(|_| action(|| {})),
                        View::new(Node::new(Role::TextInput, "").id("code").text("TPE"))
                            .on_input(|_| action(|| {})),
                    ])
                }
            },
        )
    });
    assert_panics_with("Test\nCity\nTaipei\nTPE\n", || {
        harness.wait("a selection", Duration::ZERO, |_| false);
    });
}

#[test]
fn a_timeout_does_not_consume_a_later_wake_or_replace_the_view() {
    let mut sender = None;
    let changes = Count::default();
    let mut harness = Harness::open(400., 300., |wake| sums(wake, &mut sender, &changes));
    let sender = sender.unwrap();
    let wait = |harness: &mut Harness, timeout| {
        harness.wait("sum of 12", timeout, |h| shown(h.runtime()) == "12");
    };
    assert_panics_with("no sum of 12", || wait(&mut harness, QUIET));
    assert_eq!(shown(harness.runtime()), "0");
    assert_eq!(changes.get(), 0);
    assert!(sender.send(12));
    wait(&mut harness, PATIENCE);
    assert_eq!(shown(harness.runtime()), "12");
    assert_eq!(changes.get(), 1);
    assert!(!harness.take_wake(Duration::ZERO));
}
