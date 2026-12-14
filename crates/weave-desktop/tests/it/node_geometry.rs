//! Post-layout geometry hook (`Setup::node_geometry_changed`).

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use surface::{Length, Node, Role, Style};
use surface_app::{Application, Event, NodeGeometry, Queue, ScrollTarget, View};
use weave_desktop::testing::Harness;
use weave_desktop::{Action, Sender, WeaveApp, action};
use weave_reactive::signal;

use crate::{Count, button, label, shown};

const PATIENCE: Duration = Duration::from_secs(30);

type GeometryLog = Rc<RefCell<Vec<(String, NodeGeometry)>>>;

fn tab_strip_view(tab_count: usize, status: Option<String>) -> View<Action> {
    let tabs: Vec<View<Action>> = (0..tab_count)
        .map(|i| {
            let id = format!("tab-{i}");
            View::new(
                Node::new(Role::Button, format!("Tab {i}")).id(id).styled(
                    Style::column()
                        .width(Length::Px(150.0))
                        .height(Length::Px(40.0)),
                ),
            )
        })
        .collect();
    let strip = View::new(
        Node::new(Role::Group, "Tabs").id("tabs").styled(
            Style::row()
                .width(Length::Percent(1.0))
                .height(Length::Px(40.0))
                .clip(true),
        ),
    )
    .children(tabs);
    let mut children = vec![strip];
    if let Some(text) = status {
        children.push(label(text));
    }
    View::new(Node::new(Role::Window, "Test").styled(Style::column())).children(children)
}

#[test]
fn first_layout_reports_bounds_of_each_named_node() {
    let seen: GeometryLog = Rc::default();
    let recorded = Rc::clone(&seen);
    let harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |cx| {
                cx.node_geometry_changed(["tabs", "tab-3"], move |id, geometry| {
                    recorded.borrow_mut().push((id.to_owned(), geometry));
                    false
                });
                || tab_strip_view(4, None)
            },
        )
    });

    let calls = seen.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "tabs");
    assert_eq!(calls[1].0, "tab-3");

    let tabs = calls[0].1;
    let tab_3 = calls[1].1;
    assert_eq!(tabs, harness.runtime().node_geometry("tabs").unwrap());
    assert_eq!(tab_3, harness.runtime().node_geometry("tab-3").unwrap());
    assert_eq!(tabs.bounds.width, 400.0);
    assert_eq!(tabs.scroll_offset, (0.0, 0.0));
    assert!(
        tabs.content_size.is_some_and(|(w, _)| w >= 600.0),
        "expected overflowing content width >= 600, got {:?}",
        tabs.content_size
    );
    assert_eq!(tab_3.bounds.x, 450.0);
    assert_eq!(tab_3.bounds.width, 150.0);
    assert!(!harness.runtime().needs_frame());
}

#[test]
fn scroll_by_wheel_and_queue_scroll_to_report_new_offset() {
    let seen: GeometryLog = Rc::default();
    let recorded = Rc::clone(&seen);
    let queue_slot: Rc<OnceCell<Queue<Action>>> = Rc::default();
    let keep_queue = Rc::clone(&queue_slot);
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |cx| {
                cx.attach_queue(move |queue| {
                    let _ = keep_queue.set(queue);
                });
                cx.node_geometry_changed(["tabs"], move |id, geometry| {
                    recorded.borrow_mut().push((id.to_owned(), geometry));
                    false
                });
                || tab_strip_view(5, None)
            },
        )
    });
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0].1.scroll_offset, (0.0, 0.0));
    seen.borrow_mut().clear();

    // 1. Scroll by wheel.
    assert!(
        harness
            .runtime_mut()
            .dispatch(Event::Scroll {
                x: 20.0,
                y: 20.0,
                delta_x: 60.0,
                delta_y: 0.0,
            })
            .unwrap()
    );
    harness.draw();
    {
        let calls = seen.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "tabs");
        assert_eq!(calls[0].1.scroll_offset, (60.0, 0.0));
        assert_eq!(calls[0].1, harness.runtime().node_geometry("tabs").unwrap());
    }
    seen.borrow_mut().clear();

    // 2. Scroll by Queue::scroll_to.
    queue_slot
        .get()
        .expect("queue attached")
        .scroll_to("tabs", ScrollTarget::Offset { x: 180.0, y: 0.0 });
    harness.draw();
    {
        let calls = seen.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "tabs");
        assert_eq!(calls[0].1.scroll_offset, (180.0, 0.0));
        assert_eq!(calls[0].1, harness.runtime().node_geometry("tabs").unwrap());
    }
}

#[test]
fn content_growing_and_shrinking_without_input_reports_new_geometry() {
    let seen: GeometryLog = Rc::default();
    let recorded = Rc::clone(&seen);
    let mut sender: Option<Sender<usize>> = None;
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            |cx| {
                let (count, set_count) = signal(3usize);
                sender = Some(cx.sender(move |next: usize| set_count.set(next)));
                cx.node_geometry_changed(["tabs"], move |id, geometry| {
                    recorded.borrow_mut().push((id.to_owned(), geometry));
                    false
                });
                move || tab_strip_view(count.get(), None)
            },
        )
    });
    let sender = sender.expect("setup ran");
    let initial_width = seen.borrow()[0].1.content_size.expect("content size").0;
    assert_eq!(initial_width, 450.0);
    seen.borrow_mut().clear();

    // Grow content from a background thread (no user input).
    let tx = sender.clone();
    thread::spawn(move || assert!(tx.send(5))).join().unwrap();
    assert!(harness.take_wake(PATIENCE));
    {
        let calls = seen.borrow();
        assert_eq!(calls.len(), 1);
        let wider = calls[0].1.content_size.expect("content size").0;
        assert!(
            wider > initial_width,
            "expected wider > {initial_width}, got {wider}"
        );
        assert_eq!(wider, 750.0);
    }
    seen.borrow_mut().clear();

    // Shrink content from a background thread (no user input) below viewport width.
    thread::spawn(move || assert!(sender.send(2)))
        .join()
        .unwrap();
    assert!(harness.take_wake(PATIENCE));
    {
        let calls = seen.borrow();
        assert_eq!(calls.len(), 1);
        let narrower = calls[0].1.content_size.expect("content size").0;
        assert!(
            narrower < initial_width,
            "expected narrower < {initial_width}, got {narrower}"
        );
        assert_eq!(narrower, 400.0);
    }
}

#[test]
fn window_resize_reports_new_geometry() {
    let seen: GeometryLog = Rc::default();
    let recorded = Rc::clone(&seen);
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |cx| {
                cx.node_geometry_changed(["tabs"], move |id, geometry| {
                    recorded.borrow_mut().push((id.to_owned(), geometry));
                    false
                });
                || tab_strip_view(4, None)
            },
        )
    });
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0].1.bounds.width, 400.0);
    assert_eq!(seen.borrow()[0].1.viewport.width, 400.0);
    seen.borrow_mut().clear();

    harness.resize(260.0, 220.0);

    let calls = seen.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "tabs");
    assert_eq!(calls[0].1.bounds.width, 260.0);
    assert_eq!(calls[0].1.viewport.width, 260.0);
    assert_eq!(calls[0].1.viewport.height, 220.0);
    assert!(!harness.runtime().needs_frame());
}

#[test]
fn unchanged_geometry_does_not_refire_and_rebuild_with_same_geometry_stops() {
    let calls = Count::default();
    let called = calls.clone();
    let builds = Count::default();
    let built = builds.clone();
    let title_calls = Count::default();
    let titled = title_calls.clone();
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |cx| {
                let (width, set_width) = signal(0.0f32);
                cx.title_from(move || {
                    titled.add();
                    format!("w={}", width.get())
                });
                cx.node_geometry_changed(["tabs", "tabs"], move |_, geometry| {
                    called.add();
                    set_width.set(geometry.bounds.width);
                    true
                });
                move || {
                    built.add();
                    tab_strip_view(4, Some(format!("width {}", width.get())))
                }
            },
        )
    });

    assert_eq!(
        calls.get(),
        1,
        "duplicate watched IDs and unchanged rebuild fire once"
    );
    assert_eq!(
        builds.get(),
        2,
        "initial build plus one rebuild from hook returning true"
    );
    assert_eq!(shown(harness.runtime()), "width 400");
    assert_eq!(harness.runtime().app().title(), "w=400");
    assert!(
        !harness.runtime().needs_frame(),
        "no endless frames when geometry is unchanged"
    );

    let titles_before_idle = title_calls.get();
    harness.draw();
    assert_eq!(calls.get(), 1, "idle redraw does not fire hook again");
    assert_eq!(builds.get(), 2, "idle redraw does not rebuild");
    assert_eq!(
        title_calls.get(),
        titles_before_idle,
        "idle redraw does not refresh title when geometry is unchanged"
    );
    assert!(!harness.runtime().needs_frame());
}

#[test]
fn absent_node_causes_no_call_or_error_and_fires_when_it_returns() {
    let seen: GeometryLog = Rc::default();
    let recorded = Rc::clone(&seen);
    let mut harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |cx| {
                let (visible, set_visible) = signal(false);
                cx.node_geometry_changed(["panel"], move |id, geometry| {
                    recorded.borrow_mut().push((id.to_owned(), geometry));
                    false
                });
                move || {
                    let mut children = vec![button(
                        "toggle",
                        action(move || set_visible.update(|v| *v = !*v)),
                    )];
                    if visible.get() {
                        children.push(View::new(
                            Node::new(Role::Group, "Panel").id("panel").styled(
                                Style::column()
                                    .width(Length::Px(120.0))
                                    .height(Length::Px(50.0)),
                            ),
                        ));
                    }
                    View::new(Node::new(Role::Window, "Test").styled(Style::column()))
                        .children(children)
                }
            },
        )
    });

    assert!(
        seen.borrow().is_empty(),
        "absent node causes no call and no error"
    );

    // Node appears for the first time.
    harness.runtime_mut().activate("toggle").unwrap();
    harness.draw();
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0].0, "panel");
    assert_eq!(seen.borrow()[0].1.bounds.width, 120.0);
    let first_geometry = seen.borrow()[0].1;

    // Node disappears: no call and no error.
    harness.runtime_mut().activate("toggle").unwrap();
    harness.draw();
    assert_eq!(seen.borrow().len(), 1);

    // Node comes back with the exact same geometry: hook is called again.
    harness.runtime_mut().activate("toggle").unwrap();
    harness.draw();
    assert_eq!(seen.borrow().len(), 2);
    assert_eq!(seen.borrow()[1].0, "panel");
    assert_eq!(seen.borrow()[1].1, first_geometry);
}

#[test]
fn app_without_hook_draws_no_extra_frames() {
    let builds = Count::default();
    let built = builds.clone();
    let harness = Harness::open(400.0, 300.0, |wake| {
        WeaveApp::new(
            move || wake.wake(),
            move |_| {
                move || {
                    built.add();
                    tab_strip_view(4, None)
                }
            },
        )
    });

    assert_eq!(builds.get(), 1, "an app without the hook builds only once");
    assert!(
        !harness.runtime().needs_frame(),
        "an app without the hook requests no extra frame"
    );
}
