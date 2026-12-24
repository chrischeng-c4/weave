//! The live parts of an element in the browser (ADR 0032).
//!
//! This module compiles only for `wasm32`. The native tests do not run it.
//!
//! Only [`install`] leads to this code, and only [`crate::live`] and
//! [`crate::live_tabs`] call it. So the compiler leaves it out of an app that
//! calls neither.

use std::cell::Cell;

use surface_material_html::{Element as SurfaceElement, Node};
use surface_material_html::{ElementBinding, Live};
use wasm_bindgen::JsCast;
use weave_reactive::effect;
use weave_view::{AttrValue, DomElement, View};
use web_sys::{EventInit, HtmlInputElement, HtmlTextAreaElement};

use crate::convert::to_element;
use crate::host::WeaveHost;

type Bind = fn(SurfaceElement<WeaveHost>, Vec<ElementBinding>) -> Node<WeaveHost>;

thread_local! {
    static INSTALLED: Cell<Option<Bind>> = const { Cell::new(None) };
}

/// Turns the binding on, before the first component that needs it is built.
pub(crate) fn install() {
    INSTALLED.set(Some(bind));
}

/// The binding, when something installed it.
pub(crate) fn installed() -> Option<Bind> {
    INSTALLED.get()
}

/// Binds the live parts to `element`, which has their first values.
fn bind(mut surface: SurfaceElement<WeaveHost>, bindings: Vec<ElementBinding>) -> Node<WeaveHost> {
    // The binding of a flag writes the attribute, also the first time.
    surface.attributes.retain(|(attribute, _)| {
        !bindings
            .iter()
            .any(|part| matches!(part, ElementBinding::Flag { name, .. } if *attribute == **name))
    });
    let mut element = to_element(surface);
    for binding in bindings {
        element = match binding {
            ElementBinding::Flag { name, on } => {
                element.attr(name, AttrValue::DynamicFlag(Box::new(move || on.get())))
            }
            ElementBinding::Attribute { name, value } => {
                element.on_mount(move |node| follow_attribute(node, name, value))
            }
            ElementBinding::Class { name, on } => {
                element.on_mount(move |node| follow_class(&node, name, on))
            }
            ElementBinding::Value(value) => {
                element.on_mount(move |node| follow_value(&node, value))
            }
            ElementBinding::Checked(on) => element.on_mount(move |node| follow_checked(&node, on)),
            // A kind of a later Surface keeps its first value.
            _ => element,
        };
    }
    Node::Slot(View::Element(element))
}

fn follow_attribute(node: DomElement, name: &'static str, value: Live<Option<String>>) {
    effect(move || {
        let next = value.get();
        if node.get_attribute(name) == next {
            return;
        }
        let _ = match next {
            Some(text) => node.set_attribute(name, &text),
            None => node.remove_attribute(name),
        };
    });
}

/// The script of Surface adds classes too, so this writes only its own.
fn follow_class(node: &DomElement, name: &'static str, on: Live<bool>) {
    let classes = node.class_list();
    effect(move || {
        let on = on.get();
        if classes.contains(name) != on {
            let _ = classes.toggle_with_force(name, on);
        }
    });
}

fn follow_value(node: &DomElement, value: Live<String>) {
    let changed = if let Some(input) = node.dyn_ref::<HtmlInputElement>().cloned() {
        let changed = copy(node).is_some_and(|copy: HtmlInputElement| {
            copy.set_value(&input.default_value());
            copy.value() != input.value()
        });
        let field = input.clone();
        follow_property(
            changed,
            value,
            move || input.value(),
            move |text| field.set_value(text),
        );
        changed
    } else if let Some(area) = node.dyn_ref::<HtmlTextAreaElement>().cloned() {
        let changed = copy(node).is_some_and(|copy: HtmlTextAreaElement| {
            area.default_value().is_ok_and(|first| {
                copy.set_value(&first);
                copy.value() != area.value()
            })
        });
        let field = area.clone();
        follow_property(
            changed,
            value,
            move || area.value(),
            move |text| field.set_value(text),
        );
        changed
    } else {
        false
    };
    if changed {
        tell(node, "input");
        // With the focus, the browser sends it later.
        let focused = node.owner_document().and_then(|page| page.active_element());
        if focused.as_ref() != Some(node) {
            tell(node, "change");
        }
    }
}

/// A copy of the control that is not in the page. It shows what the browser
/// makes of a text: it changes some, for example a line break of Windows.
fn copy<T: JsCast>(node: &DomElement) -> Option<T> {
    node.clone_node().ok()?.dyn_into().ok()
}

fn follow_checked(node: &DomElement, on: Live<bool>) {
    let Some(input) = node.dyn_ref::<HtmlInputElement>().cloned() else {
        return;
    };
    let changed = input.checked() != input.default_checked();
    // A browser sends no event for a radio that went off.
    let silent = input.type_() == "radio" && !input.checked();
    let control = input.clone();
    follow_property(
        changed,
        on,
        move || input.checked(),
        move |on| control.set_checked(*on),
    );
    if changed && !silent {
        tell(node, "input");
        tell(node, "change");
    }
}

/// Writes each new value to the property. When the user `changed` the control
/// before the island started, its first value stays: the last change wins.
fn follow_property<T: PartialEq + 'static>(
    changed: bool,
    value: Live<T>,
    read: impl Fn() -> T + 'static,
    write: impl Fn(&T) + 'static,
) {
    let mut keep = changed;
    effect(move || {
        let next = value.get();
        // The same value would move the cursor of a field.
        if !std::mem::take(&mut keep) && read() != next {
            write(&next);
        }
    });
}

/// Sends an event that the island missed, so that its signal gets the value.
fn tell(node: &DomElement, name: &str) {
    let init = EventInit::new();
    init.set_bubbles(true);
    if let Ok(event) = web_sys::Event::new_with_event_init_dict(name, &init) {
        let _ = node.dispatch_event(&event);
    }
}
