//! The mount hook on the server: it compiles, it never runs, and the HTML is the same.

#![deny(unused_parens, unused_braces)]

use std::cell::Cell;
use std::rc::Rc;

use weave::{View, el, on_cleanup, render, scope, view};

fn html(view: View) -> String {
    render(view).html
}

#[test]
fn view_expands_on_mount_to_the_hook_method() {
    let ran = Rc::new(Cell::new(false));
    let flag = Rc::clone(&ran);
    let with_hook = html(view! {
        <canvas id="c" width="10" on:mount=move |node| { let _ = node; flag.set(true); }></canvas>
    });
    let without_hook = html(view! { <canvas id="c" width="10"></canvas> });
    assert_eq!(with_hook, without_hook);
    assert!(with_hook.contains("<canvas"), "{with_hook}");
    assert!(!with_hook.contains("mount"), "{with_hook}");
    assert!(!ran.get());
}

#[test]
fn view_keeps_other_events_and_the_hook_together() {
    let html = html(view! {
        <button on:click=move |_| {} on:mount=move |node| { let _ = node; }>"go"</button>
    });
    assert_eq!(html, "<button>go</button>");
}

#[test]
fn the_builder_method_gives_the_same_html() {
    let ran = Rc::new(Cell::new(false));
    let flag = Rc::clone(&ran);
    let built = el("canvas").attr("id", "c").on_mount(move |node| {
        let _ = node;
        flag.set(true);
    });
    assert_eq!(html(built.into()), r#"<canvas id="c"></canvas>"#);
    assert!(!ran.get());
}

#[test]
fn on_cleanup_in_island_code_does_not_change_the_server_html() {
    // The renderer runs an island in a scope and drops the scope: the cleanup
    // is not a browser-only call, so it must be safe on the server.
    let ((), owner) = scope(|| on_cleanup(|| {}));
    owner.dispose();
    assert_eq!(html(view! { <p>"x"</p> }), "<p>x</p>");
}
