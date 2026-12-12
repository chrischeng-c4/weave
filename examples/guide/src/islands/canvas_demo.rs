//! A 2D canvas that the island draws on through the mount hook.
//!
//! The hook, the effect and the cleanup run only in the browser. On the server
//! the island renders the same `<canvas>`, and nothing else.

use weave::{DomElement, ReadSignal, View, island, signal, view};

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// The second copy of the canvas, made with `mount_owned`.
    static COPY: RefCell<Option<weave::Mounted>> = const { RefCell::new(None) };
}

/// Draws a disc whose colour follows `hue`. Runs in the browser.
#[cfg(target_arch = "wasm32")]
fn draw(node: DomElement, hue: ReadSignal<u32>) {
    use wasm_bindgen::JsCast;
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};
    use weave::on_cleanup;

    let connected = node.is_connected();
    let Ok(canvas) = node.dyn_into::<HtmlCanvasElement>() else {
        return;
    };
    let _ = canvas.set_attribute("data-connected", &connected.to_string());
    let Some(context) = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    // The effect belongs to the island: unmount stops it.
    weave::effect(move || {
        context.clear_rect(0.0, 0.0, 120.0, 120.0);
        context.set_fill_style_str(&format!("hsl({}, 70%, 50%)", hue.get()));
        context.begin_path();
        let _ = context.arc(60.0, 60.0, 50.0, 0.0, std::f64::consts::TAU);
        context.fill();
    });
    // Evidence for the manual check: this runs before the node leaves, and the
    // signal is still readable. `body` outlives the island.
    let body = canvas.owner_document().and_then(|document| document.body());
    let id = canvas.id();
    on_cleanup(move || {
        if let Some(body) = body {
            let _ = body.set_attribute(
                &format!("data-cleanup-{id}"),
                &format!("hue={} connected={}", hue.get_untracked(), canvas.is_connected()),
            );
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn draw(node: DomElement, hue: ReadSignal<u32>) {
    let _ = (node, hue);
}

#[cfg(target_arch = "wasm32")]
fn mount_copy() {
    use wasm_bindgen::JsCast;

    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Some(slot) = document.get_element_by_id("copy") else {
        return;
    };
    COPY.with(|copy| {
        if copy.borrow().is_some() {
            return;
        }
        let (hue, _) = signal(200);
        let view = view! { <canvas id="copy-canvas" width="120" height="120" on:mount=move |node| draw(node, hue)></canvas> };
        *copy.borrow_mut() = Some(weave::mount_owned(view, slot.unchecked_ref()));
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn mount_copy() {}

#[cfg(target_arch = "wasm32")]
fn unmount_copy() {
    COPY.with(|copy| {
        if let Some(mounted) = copy.borrow_mut().take() {
            mounted.unmount();
            // A second call does nothing.
            mounted.unmount();
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn unmount_copy() {}

#[island]
pub fn CanvasDemo(label: String) -> View {
    let (hue, set_hue) = signal(10_u32);
    view! {
        <p>{label}</p>
        <canvas id="demo-canvas" width="120" height="120" on:mount=move |node| draw(node, hue)></canvas>
        <p>
            <button id="next" type="button" on:click=move |_| set_hue.update(|hue| *hue = (*hue + 80) % 360)>"Next colour"</button>
            <button id="mount-copy" type="button" on:click=move |_| mount_copy()>"Mount a copy"</button>
            <button id="unmount-copy" type="button" on:click=move |_| unmount_copy()>"Unmount the copy"</button>
        </p>
        <div id="copy"></div>
        <p>
            <button id="mount-tiny" type="button" on:click=move |_| tiny_mount()>"Mount the small island"</button>
            <button id="unmount-tiny" type="button" on:click=move |_| tiny_unmount()>"Unmount it"</button>
            <button id="bump" type="button" on:click=move |_| tiny_bump()>"Write the outer signal"</button>
        </p>
        <div id="tiny-slot"></div>
    }
}

#[cfg(target_arch = "wasm32")]
use super::tiny::{bump as tiny_bump, mount_tiny as tiny_mount, unmount_tiny as tiny_unmount};

#[cfg(not(target_arch = "wasm32"))]
fn tiny_mount() {}
#[cfg(not(target_arch = "wasm32"))]
fn tiny_unmount() {}
#[cfg(not(target_arch = "wasm32"))]
fn tiny_bump() {}
