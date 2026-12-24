//! Tabs that follow a signal (ADR 0032). Surface has no live option for them.

use surface_material_html::{Element, ElementBinding, Host, Live, Node, TabsOptions};
use weave_view::{Event, View};

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders Material 3 tabs like [`crate::tabs`], with an active tab that
/// follows `active`: the index of the tab. It wins over the `active_index` of
/// the options.
///
/// Write the index in the handler of `on_change`, where [`selected_tab`] gives
/// it. Returns `None` when [`crate::tabs`] does, also when the first index has
/// no tab. A later index without a tab selects none.
///
/// ```
/// use weave_reactive::signal;
/// use weave_surface::{TabItem, TabsOptions, live, live_tabs, on_event, selected_tab};
/// use weave_view::View;
///
/// let (active, set_active) = signal(0_usize);
/// let options = TabsOptions::new("views", "Views")
///     .tab(TabItem::new("list", "List", View::Empty))
///     .tab(TabItem::new("board", "Board", View::Empty))
///     .on_change(on_event(move |event| {
///         if let Some(index) = selected_tab(&event) {
///             set_active.set(index);
///         }
///     }));
/// assert!(live_tabs(options, live(active)).is_some());
/// ```
pub fn live_tabs(options: TabsOptions<'_, WeaveHost>, active: Live<usize>) -> Option<View> {
    #[cfg(target_arch = "wasm32")]
    crate::bind::install();
    let options = options.active_index(active.get());
    let mut tree = surface_material_html::tabs(options)?;
    bind_tabs(tab_list(&mut tree)?, &active);
    Some(to_view(tree))
}

/// The element around the tabs. It comes before the panels, which can hold
/// other tabs.
fn tab_list(node: &mut Node<WeaveHost>) -> Option<&mut Element<WeaveHost>> {
    let Node::Element(element) = node else {
        return None;
    };
    if has_role(element, "tablist") {
        return Some(element);
    }
    element.children.iter_mut().find_map(tab_list)
}

fn has_role(element: &Element<WeaveHost>, role: &str) -> bool {
    element.attributes.iter().any(|(name, value)| {
        name == "role" && matches!(value, surface_material_html::Value::Text(text) if text == role)
    })
}

fn bind_tabs(list: &mut Element<WeaveHost>, active: &Live<usize>) {
    list.children = std::mem::take(&mut list.children)
        .into_iter()
        .enumerate()
        .map(|(index, child)| match child {
            Node::Element(tab) => {
                let active = active.clone();
                let on = Live::new(move || active.get() == index);
                let name = "aria-selected";
                WeaveHost::bind_element(tab, vec![ElementBinding::Flag { name, on }])
            }
            other => other,
        })
        .collect();
}

/// The index of the selected tab, in a handler of `on_change` of
/// [`TabsOptions`]. `None` when the event is not from tabs, and on the server.
#[cfg(target_arch = "wasm32")]
pub fn selected_tab(event: &Event) -> Option<usize> {
    use wasm_bindgen::JsCast;

    let raw = event.raw();
    // The events of a panel come here too, also those of other tabs in it.
    if raw.target() != raw.current_target() {
        return None;
    }
    let root = raw.target()?.dyn_into::<web_sys::Element>().ok()?;
    let list = root.query_selector("[role=tablist]").ok()??;
    let tabs = list.children();
    (0..tabs.length())
        .find(|index| {
            let tab = tabs.item(*index);
            tab.and_then(|tab| tab.get_attribute("aria-selected"))
                .as_deref()
                == Some("true")
        })
        .and_then(|index| usize::try_from(index).ok())
}

/// The index of the selected tab, in a handler of `on_change` of
/// [`TabsOptions`]. `None` when the event is not from tabs, and on the server.
#[cfg(not(target_arch = "wasm32"))]
pub fn selected_tab(event: &Event) -> Option<usize> {
    let _ = event;
    None
}
