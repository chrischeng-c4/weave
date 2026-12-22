//! The bridge in a `surface_app::Runtime`, which needs no window.

mod animation;
mod driver;
mod hooks;
mod latest;
mod modifiers;
mod node_geometry;
mod notify;
mod state;
mod testing;
mod title;
mod view_lifetime;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use surface::{Node, Role};
use surface_app::{Application, Runtime, View};
use weave_desktop::{Action, Sender, WeaveApp, action};
use weave_reactive::{effect, on_cleanup, scope, signal};

/// A counter that the test and a closure share.
#[derive(Clone, Default)]
struct Count(Rc<Cell<usize>>);

impl Count {
    fn add(&self) {
        self.0.set(self.0.get() + 1);
    }

    fn get(&self) -> usize {
        self.0.get()
    }
}

fn button(id: &str, action: Action) -> View<Action> {
    View::new(Node::new(Role::Button, id).id(id)).on_press(action)
}

fn label(text: String) -> View<Action> {
    View::new(Node::new(Role::Text, text).id("label"))
}

fn window(children: impl IntoIterator<Item = View<Action>>) -> View<Action> {
    View::new(Node::new(Role::Window, "Test")).children(children)
}

fn shown(runtime: &Runtime<WeaveApp>) -> &str {
    let dom = runtime.dom();
    let id = dom.by_id("label").expect("the view has a label");
    dom.get(id).expect("the label is in the DOM").name()
}

#[test]
fn an_action_updates_the_view() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            cx.title("Counter");
            let (count, set_count) = signal(0);
            move || {
                window([
                    label(format!("count {}", count.get())),
                    button("add", action(move || set_count.update(|n| *n += 1))),
                ])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(runtime.app().title(), "Counter");
    assert_eq!(shown(&runtime), "count 0");

    runtime.activate("add").unwrap();

    assert_eq!(shown(&runtime), "count 1");
}

#[test]
fn several_writes_in_one_action_rebuild_once() {
    let builds = Count::default();
    let effects = Count::default();
    let (built, ran) = (builds.clone(), effects.clone());
    let app = WeaveApp::new(
        || {},
        move |_| {
            let (first, set_first) = signal(0);
            let (second, set_second) = signal(0);
            effect(move || {
                first.get();
                second.get();
                ran.add();
            });
            move || {
                built.add();
                window([
                    label(format!("{} {}", first.get(), second.get())),
                    button(
                        "both",
                        action(move || {
                            set_first.set(1);
                            set_first.set(2);
                            set_second.set(3);
                        }),
                    ),
                ])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!((builds.get(), effects.get()), (1, 1));

    runtime.activate("both").unwrap();

    assert_eq!(builds.get(), 2, "one rebuild for three writes");
    assert_eq!(
        effects.get(),
        2,
        "writes in one action are batched into one effect run"
    );
    assert_eq!(shown(&runtime), "2 3");
}

#[test]
fn a_background_result_reaches_a_signal_through_wake() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let builds = Count::default();
    let built = builds.clone();
    let mut sender = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (results, set_results) = signal(String::new());
            sender = Some(cx.sender(move |value: u32| {
                set_results.update(|all| all.push_str(&format!("{value};")));
            }));
            move || {
                built.add();
                window([label(results.get())])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let sender: Sender<u32> = sender.expect("setup ran");

    thread::spawn(move || {
        assert!(sender.send(1));
        assert!(sender.send(2));
    })
    .join()
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert_eq!(shown(&runtime), "", "nothing changes before the wake");

    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "1;2;");
    assert_eq!(builds.get(), 2, "one rebuild for two values");
}

#[test]
fn rebuilds_do_not_pile_up_signals_or_effects() {
    let made = Count::default();
    let cleaned = Count::default();
    let runs = Count::default();
    let (made_in_view, cleaned_in_view, ran) = (made.clone(), cleaned.clone(), runs.clone());
    let write_root = Rc::new(RefCell::new(None));
    let keep_write = Rc::clone(&write_root);
    let app = WeaveApp::new(
        || {},
        move |_| {
            let (tick, set_tick) = signal(0);
            let (other, set_other) = signal(0);
            *keep_write.borrow_mut() = Some(set_other);
            move || {
                let (local, _) = signal(tick.get());
                made_in_view.add();
                let cleaned = cleaned_in_view.clone();
                on_cleanup(move || cleaned.add());
                let ran = ran.clone();
                effect(move || {
                    other.get();
                    ran.add();
                });
                window([
                    label(local.get().to_string()),
                    button("tick", action(move || set_tick.update(|n| *n += 1))),
                ])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    for _ in 0..50 {
        runtime.activate("tick").unwrap();
    }
    assert_eq!(made.get(), 51);
    assert_eq!(cleaned.get(), 49, "only the last two runs stay alive");

    let before = runs.get();
    write_root.borrow().expect("setup ran").set(1);
    assert_eq!(runs.get() - before, 2, "only two view effects still listen");

    drop(runtime);
    assert_eq!(cleaned.get(), 51);
}

#[test]
fn a_rejected_view_leaves_the_old_actions_working() {
    let app = WeaveApp::new(
        || {},
        |_| {
            let (broken, set_broken) = signal(false);
            move || {
                let (local, set_local) = signal(0);
                let mut children = vec![
                    button("break", action(move || set_broken.set(true))),
                    button(
                        "local",
                        action(move || set_local.set(local.get_untracked() + 1)),
                    ),
                ];
                if broken.get() {
                    children.push(button("break", action(|| {})));
                }
                window(children)
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert!(runtime.activate("break").is_err(), "a duplicate ID");

    // The old view is still bound, and it uses a signal of its own run.
    assert!(runtime.activate("local").is_err());
}

#[test]
fn cleanups_run_when_the_app_ends() {
    let cleaned = Count::default();
    let in_setup = cleaned.clone();
    let app = WeaveApp::new(
        || {},
        move |_| {
            on_cleanup(move || in_setup.add());
            || window([])
        },
    );
    let runtime = Runtime::new(app).unwrap();
    assert_eq!(cleaned.get(), 0);

    drop(runtime);

    assert_eq!(cleaned.get(), 1);
}

#[test]
fn a_late_result_is_dropped() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let mut sender = None;
    let app = WeaveApp::new(
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        },
        |cx| {
            let (value, set_value) = signal(0);
            sender = Some(cx.sender(move |next: u32| set_value.set(next)));
            move || window([label(value.get().to_string())])
        },
    );
    let runtime = Runtime::new(app).unwrap();
    let sender = sender.expect("setup ran");
    drop(runtime);

    let sent = thread::spawn(move || sender.send(7)).join().unwrap();

    assert!(!sent);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}

/// A native menu needs its actions in `HostConfig`, before the app exists.
#[test]
fn an_action_made_before_the_app_reaches_its_view() {
    let ((folder, set_folder), outer) = scope(|| signal(String::from("none")));
    let menu = action(move || set_folder.set("opened".to_owned()));
    let from_caller = String::from("Folder");

    let app = WeaveApp::new(
        || {},
        move |cx| {
            cx.title(from_caller);
            move || window([label(folder.get())])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(runtime.app().title(), "Folder");
    runtime.apply(menu).unwrap();

    assert_eq!(shown(&runtime), "opened");
    drop(runtime);
    outer.dispose();
}

#[test]
fn many_values_of_one_task_give_one_rebuild_per_wake() {
    let builds = Count::default();
    let built = builds.clone();
    let mut sender = None;
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (total, set_total) = signal(0);
            sender = Some(cx.sender(move |value: u32| set_total.update(|total| *total += value)));
            move || {
                built.add();
                window([label(total.get().to_string())])
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    let sender = sender.expect("setup ran");

    thread::spawn(move || (1..=3).for_each(|value| assert!(sender.send(value))))
        .join()
        .unwrap();
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "6");
    assert_eq!(builds.get(), 2);
}

#[test]
fn many_values_in_one_wake_run_effects_once() {
    let effects = Count::default();
    let ran = effects.clone();
    let (app, sender) = WeaveApp::with_state(
        || {},
        move |cx| {
            let (total, set_total) = signal(0u32);
            effect(move || {
                total.get();
                ran.add();
            });
            let sender = cx.sender(move |value: u32| set_total.update(|t| *t += value));
            (sender, move || window([label(total.get().to_string())]))
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    assert_eq!(effects.get(), 1);

    thread::spawn(move || (1..=5).for_each(|v| assert!(sender.send(v))))
        .join()
        .unwrap();
    runtime.wake().unwrap();

    assert_eq!(shown(&runtime), "15");
    assert_eq!(
        effects.get(),
        2,
        "draining five messages in one wake runs effects once"
    );
}

#[test]
fn consecutive_refused_views_keep_the_active_scope_alive() {
    let cleaned = Count::default();
    let cleaned_in_view = cleaned.clone();
    let local_clicks = Count::default();
    let clicked = local_clicks.clone();
    let app = WeaveApp::new(
        || {},
        move |_| {
            let (broken, set_broken) = signal(false);
            move || {
                let (local, set_local) = signal(0u32);
                let cleaned = cleaned_in_view.clone();
                on_cleanup(move || cleaned.add());
                let clicked = clicked.clone();
                let mut children = vec![
                    button("break", action(move || set_broken.set(true))),
                    button("fix", action(move || set_broken.set(false))),
                    button(
                        "local",
                        action(move || {
                            set_local.set(local.get_untracked() + 1);
                            clicked.add();
                        }),
                    ),
                ];
                if broken.get() {
                    children.push(button("break", action(|| {})));
                }
                window(children)
            }
        },
    );
    let mut runtime = Runtime::new(app).unwrap();
    // First refused view.
    assert!(runtime.activate("break").is_err(), "duplicate ID");

    // Four more consecutive refused views triggered from the still-installed
    // initial view's action using a signal created in that initial view's scope.
    for expected in 1..=4 {
        assert!(runtime.activate("local").is_err());
        assert_eq!(local_clicks.get(), expected);
    }
    // Refused candidates before the latest one were disposed; the active scope stayed alive.
    assert_eq!(cleaned.get(), 4);

    // Recovering installs a new valid view and cleans up the last refused scope.
    runtime.activate("fix").unwrap();
    assert_eq!(cleaned.get(), 5);

    // One more accepted rebuild disposes the original installed view's scope.
    runtime.activate("local").unwrap();
    assert_eq!(cleaned.get(), 6);
}
