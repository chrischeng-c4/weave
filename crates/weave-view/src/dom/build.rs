//! Create new DOM nodes and bind events for both fresh and hydrated elements.

use super::keyed::build_for_before;
use super::show::build_show_before;
use super::{DeferredHook, Listeners, MATHML_NS, Mount, Ns, SVG_NS, collect_nodes_between};
use crate::event::Event;
use crate::view::{AttrValue, Element, View};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Document, Node};

pub(super) fn build_before_with_nodes(
    view: View,
    parent: &Node,
    before: Option<&Node>,
    document: Document,
    ns: Ns,
) -> (Vec<Node>, Listeners, Vec<DeferredHook>) {
    let prev_sibling = match before {
        Some(anchor) => anchor.previous_sibling(),
        None => parent.last_child(),
    };
    let mut mount = Mount::new(document);
    build_before(view, parent, before, &mut mount, ns);
    let nodes = collect_nodes_between(parent, prev_sibling.as_ref(), before);
    (nodes, mount.listeners, mount.hooks)
}

pub(super) fn build_before(
    view: View,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
    match view {
        View::Empty | View::Head(_) => {}
        View::Text(text) => {
            let node = mount.document.create_text_node(&text);
            let _ = parent.insert_before(&node, before);
        }
        View::Dynamic(text) => {
            let node = mount.document.create_text_node("");
            let _ = parent.insert_before(&node, before);
            weave_reactive::effect(move || node.set_data(&text()));
        }
        View::Element(element) => build_element_before(element, parent, before, mount, ns),
        View::Fragment(children) => {
            for child in children {
                build_before(child, parent, before, mount, ns);
            }
        }
        View::Island(island) => build_before((island.body)(), parent, before, mount, ns),
        View::Show(show) => build_show_before(show, parent, before, mount, ns),
        View::For(list) => build_for_before(list, parent, before, mount, ns),
    }
}

fn build_element_before(
    element: Element,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
    let own = ns.of(&element.tag);
    let created = match own {
        Ns::Html => mount.document.create_element(&element.tag),
        Ns::Svg => mount.document.create_element_ns(Some(SVG_NS), &element.tag),
        Ns::MathMl => mount
            .document
            .create_element_ns(Some(MATHML_NS), &element.tag),
    };
    let Ok(node) = created else {
        return;
    };
    let inner = own.children(&element.tag);
    for (name, value) in element.attrs {
        match value {
            AttrValue::Flag(false) => {}
            AttrValue::Flag(true) => {
                let _ = node.set_attribute(&name, "");
            }
            AttrValue::Text(text) => {
                let _ = node.set_attribute(&name, &text);
            }
            AttrValue::DynamicFlag(flag) => {
                let node = node.clone();
                weave_reactive::effect(move || {
                    if flag() {
                        let _ = node.set_attribute(&name, "");
                    } else {
                        let _ = node.remove_attribute(&name);
                    }
                });
            }
            AttrValue::Dynamic(text) => {
                let node = node.clone();
                weave_reactive::effect(move || {
                    let _ = node.set_attribute(&name, &text());
                });
            }
        }
    }
    attach_listeners(&node, element.listeners, &mut mount.listeners);
    for hook in element.mount_hooks {
        let el = node.clone();
        mount.hooks.push(Box::new(move || hook(el)));
    }
    for child in element.children {
        build_before(child, &node, None, mount, inner);
    }
    let _ = parent.insert_before(&node, before);
}

pub(super) fn attach_listeners(
    node: &web_sys::Element,
    listeners: Vec<(std::borrow::Cow<'static, str>, crate::view::Listener)>,
    out: &mut Listeners,
) {
    for (name, mut handler) in listeners {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            handler(Event::new(event));
        });
        let _ = node.add_event_listener_with_callback(&name, callback.as_ref().unchecked_ref());
        out.push((node.clone().unchecked_into(), name.into_owned(), callback));
    }
}
