//! Conversion from `surface_material_html::Node<WeaveHost>` into `weave_view::View`.

use surface_material_html::{Element as SurfaceElement, Event as SurfaceEvent, Node, Value};
use weave_view::{Element, View, el};

use crate::host::WeaveHost;

/// Maps a Surface [`SurfaceEvent`] to its DOM event name.
///
/// Returns `None` for any future `#[non_exhaustive]` event variant not yet
/// known to this crate.
pub fn event_name(event: SurfaceEvent) -> Option<&'static str> {
    match event {
        SurfaceEvent::Click => Some("click"),
        SurfaceEvent::Input => Some("input"),
        SurfaceEvent::Change => Some("change"),
        SurfaceEvent::Submit => Some("submit"),
        SurfaceEvent::Close => Some("close"),
        SurfaceEvent::Toggle => Some("toggle"),
        SurfaceEvent::KeyDown => Some("keydown"),
        _ => None,
    }
}

/// Converts a Surface [`Node<WeaveHost>`] tree directly into a Weave [`View`].
///
/// Text nodes are passed raw without pre-escaping so Weave's renderer escapes
/// them exactly once. Attributes (`Text` and `Flag`), DOM event listeners, and
/// nested [`View`] slots are preserved directly.
pub fn to_view(node: Node<WeaveHost>) -> View {
    match node {
        Node::Element(element) => View::Element(to_element(element)),
        Node::Text(text) => View::Text(text),
        Node::Slot(slot) => slot,
    }
}

/// Converts a sequence of Surface [`Node<WeaveHost>`] items into a [`View::Fragment`].
pub fn to_views(nodes: impl IntoIterator<Item = Node<WeaveHost>>) -> View {
    View::Fragment(nodes.into_iter().map(to_view).collect())
}

pub(crate) fn to_element(element: SurfaceElement<WeaveHost>) -> Element {
    let mut out = el(element.tag);

    for (name, value) in element.attributes {
        out = match value {
            Value::Text(text) => out.attr(name, text),
            Value::Flag(flag) => out.attr(name, flag),
            _ => out,
        };
    }

    #[cfg(target_arch = "wasm32")]
    for (event, handler) in element.events {
        if let Some(name) = event_name(event) {
            out = out.on(name, handler.into_fn());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let _ = element.events;

    for child in element.children {
        out = out.child(to_view(child));
    }

    out
}
