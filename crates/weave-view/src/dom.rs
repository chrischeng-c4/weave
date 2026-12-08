//! The browser side: a view tree to DOM nodes.
//!
//! This module compiles only for `wasm32`. The native tests do not run it.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Document, Node};

use crate::event::Event;
use crate::island::IslandEntry;
use crate::view::{AttrValue, Element, View};

/// Builds the DOM nodes of `view` and appends them to `parent`.
///
/// A reactive text or attribute gets one effect, so call this inside a
/// reactive scope.
pub fn mount(view: View, parent: &Node) {
    if let Some(document) = document() {
        build(view, parent, &document);
    }
}

/// Finds each `weave-island` element of the page and mounts its island.
///
/// The new nodes replace the HTML that the server rendered for the island.
/// An element with a name or props that this app does not know stays as it is.
pub fn mount_islands(entries: &[IslandEntry]) {
    let Some(document) = document() else {
        return;
    };
    let Ok(elements) = document.query_selector_all("weave-island") else {
        return;
    };
    for index in 0..elements.length() {
        let Some(element) = elements
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        // An island inside an island is mounted by its parent, which already
        // took this element out of the document.
        if !element.is_connected() {
            continue;
        }
        let name = element.get_attribute("data-name").unwrap_or_default();
        let props = element.get_attribute("data-props").unwrap_or_default();
        let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
            continue;
        };
        let ((), scope) = weave_reactive::scope(|| {
            if let Some(view) = (entry.build)(&props) {
                element.set_inner_html("");
                build(view, &element, &document);
            }
        });
        scope.leak();
    }
}

fn document() -> Option<Document> {
    web_sys::window()?.document()
}

fn build(view: View, parent: &Node, document: &Document) {
    match view {
        View::Empty => {}
        View::Text(text) => {
            let _ = parent.append_child(&document.create_text_node(&text));
        }
        View::Dynamic(text) => {
            let node = document.create_text_node("");
            let _ = parent.append_child(&node);
            weave_reactive::effect(move || node.set_data(&text()));
        }
        View::Element(element) => build_element(element, parent, document),
        View::Fragment(children) => {
            for child in children {
                build(child, parent, document);
            }
        }
        View::Island(island) => build((island.body)(), parent, document),
        // The server writes the head. An island does not change it.
        View::Head(_) => {}
    }
}

fn build_element(element: Element, parent: &Node, document: &Document) {
    let Ok(node) = document.create_element(&element.tag) else {
        return;
    };
    for (name, value) in element.attrs {
        match value {
            AttrValue::Flag(false) => {}
            AttrValue::Flag(true) => {
                let _ = node.set_attribute(&name, "");
            }
            AttrValue::Text(text) => {
                let _ = node.set_attribute(&name, &text);
            }
            AttrValue::Dynamic(text) => {
                let node = node.clone();
                weave_reactive::effect(move || {
                    let _ = node.set_attribute(&name, &text());
                });
            }
        }
    }
    for (name, mut handler) in element.listeners {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            handler(Event::new(event));
        });
        let _ = node.add_event_listener_with_callback(&name, callback.as_ref().unchecked_ref());
        // The listener lives as long as the page. The MVP does not unmount an island.
        callback.forget();
    }
    for child in element.children {
        build(child, &node, document);
    }
    let _ = parent.append_child(&node);
}
