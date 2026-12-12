//! A title that follows the state.

use surface_app::{Application, CloseDecision, Runtime};
use weave_desktop::{WeaveApp, action};
use weave_reactive::{scope, signal};

use crate::{button, window};

#[test]
fn a_title_follows_the_state() {
    let mut sender = None;
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (name, set_name) = signal(String::from("Empty"));
            cx.title_from(move || name.get());
            sender = Some(cx.sender(move |next: &'static str| set_name.set(next.to_owned())));
            move || {
                window([button(
                    "open",
                    action(move || set_name.set("Opened".to_owned())),
                )])
            }
        },
    );
    assert_eq!(app.title(), "Empty");
    let mut runtime = Runtime::new(app).unwrap();

    runtime.activate("open").unwrap();
    assert_eq!(runtime.app().title(), "Opened");

    sender.expect("setup ran").send("Loaded");
    runtime.wake().unwrap();
    assert_eq!(runtime.app().title(), "Loaded");
}

/// The native host reads the title when it makes the window, which is after
/// `Runtime::new`.
#[test]
fn a_write_before_the_runtime_is_in_the_first_title() {
    let ((name, set_name), outer) = scope(|| signal(String::from("Empty")));
    let app = WeaveApp::new(
        || {},
        move |cx| {
            cx.title_from(move || name.get());
            || window([])
        },
    );
    set_name.set("Folder".to_owned());

    let runtime = Runtime::new(app).unwrap();

    assert_eq!(runtime.app().title(), "Folder");
    drop(runtime);
    outer.dispose();
}

#[test]
fn the_last_of_a_fixed_title_and_a_title_function_wins() {
    let fixed = WeaveApp::new(
        || {},
        |cx| {
            cx.title_from(|| "function".to_owned());
            cx.title("fixed");
            || window([])
        },
    );
    assert_eq!(fixed.title(), "fixed");

    let function = WeaveApp::new(
        || {},
        |cx| {
            cx.title("fixed");
            cx.title_from(|| "function".to_owned());
            || window([])
        },
    );
    assert_eq!(function.title(), "function");
}

#[test]
fn a_title_follows_the_window_hooks() {
    let app = WeaveApp::new(
        || {},
        |cx| {
            let (name, set_name) = signal("Start");
            cx.title_from(move || name.get().to_owned());
            cx.viewport_changed(move |_, _| {
                set_name.set("Resized");
                false
            });
            cx.close_requested(move || {
                set_name.set("Unsaved");
                CloseDecision::Cancel
            });
            || window([])
        },
    );
    let mut runtime = Runtime::new(app).unwrap();

    runtime.set_viewport(800.0, 600.0).unwrap();
    assert_eq!(runtime.app().title(), "Resized");

    assert!(!runtime.request_close().unwrap());
    assert_eq!(runtime.app().title(), "Unsaved");
}
