//! Reactive control flow: conditional rendering ([`Show`]) and keyed lists ([`For`]).

use std::fmt::Display;

use weave_reactive::ReadSignal;

use crate::into_view::IntoView;
use crate::view::{Element, View};

/// A boolean condition for [`Show`].
///
/// Accepts a `bool`, a [`ReadSignal<bool>`], or any closure `Fn() -> bool + 'static`.
pub struct Condition {
    #[cfg(not(target_arch = "wasm32"))]
    value: bool,
    #[cfg(target_arch = "wasm32")]
    eval: Box<dyn Fn() -> bool>,
}

impl From<bool> for Condition {
    fn from(value: bool) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self { value }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                eval: Box::new(move || value),
            }
        }
    }
}

impl From<ReadSignal<bool>> for Condition {
    fn from(signal: ReadSignal<bool>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                value: signal.get(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                eval: Box::new(move || signal.get()),
            }
        }
    }
}

impl<F> From<F> for Condition
where
    F: Fn() -> bool + 'static,
{
    fn from(f: F) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self { value: f() }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self { eval: Box::new(f) }
        }
    }
}

/// A branch value for [`Show`] (for example `fallback`).
///
/// Accepts a closure `Fn() -> V` (where `V: IntoView`), a [`View`], an
/// [`Element`], `()`, `&'static str`, or `String`.
pub struct ShowFallback {
    #[cfg(not(target_arch = "wasm32"))]
    inner: FallbackKind,
    #[cfg(target_arch = "wasm32")]
    pub(crate) branch: ShowBranch,
}

#[cfg(not(target_arch = "wasm32"))]
enum FallbackKind {
    Factory(Box<dyn FnOnce() -> View>),
    Static(View),
}

#[cfg(not(target_arch = "wasm32"))]
impl ShowFallback {
    fn evaluate(self) -> View {
        match self.inner {
            FallbackKind::Factory(build) => build(),
            FallbackKind::Static(view) => view,
        }
    }
}

impl<F, V> From<F> for ShowFallback
where
    F: Fn() -> V + 'static,
    V: IntoView,
{
    fn from(f: F) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                inner: FallbackKind::Factory(Box::new(move || f().into_view())),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                branch: ShowBranch::Factory(Box::new(move || f().into_view())),
            }
        }
    }
}

impl From<View> for ShowFallback {
    fn from(view: View) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                inner: FallbackKind::Static(view),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                branch: ShowBranch::Static(Box::new(view)),
            }
        }
    }
}

impl From<Element> for ShowFallback {
    fn from(element: Element) -> Self {
        Self::from(View::Element(element))
    }
}

impl From<()> for ShowFallback {
    fn from((): ()) -> Self {
        Self::from(View::Empty)
    }
}

impl From<&'static str> for ShowFallback {
    fn from(text: &'static str) -> Self {
        Self::from(text.into_view())
    }
}

impl From<String> for ShowFallback {
    fn from(text: String) -> Self {
        Self::from(text.into_view())
    }
}

/// Internal representation of one branch of [`ShowView`] in the browser.
#[cfg(target_arch = "wasm32")]
pub(crate) enum ShowBranch {
    Factory(Box<dyn Fn() -> View>),
    Static(Box<View>),
}

/// The payload of [`View::Show`].
#[cfg(not(target_arch = "wasm32"))]
pub struct ShowView {
    pub(crate) body: Box<View>,
}

/// The payload of [`View::Show`].
#[cfg(target_arch = "wasm32")]
pub struct ShowView {
    pub(crate) when: Box<dyn Fn() -> bool>,
    pub(crate) then: ShowBranch,
    pub(crate) fallback: ShowBranch,
}

/// The arguments of [`Show`].
///
/// Use in `view!` as `<Show when=move || open.get() fallback=|| view! { ... }>...</Show>`.
pub struct ShowProps {
    /// Condition that chooses between `children` (`true`) and `fallback` (`false`).
    pub when: Condition,
    /// View or view factory rendered when `when` is `false`.
    pub fallback: ShowFallback,
    /// View rendered when `when` is `true`.
    pub children: View,
}

/// Conditionally renders `children` when `when` is `true`, otherwise `fallback`.
///
/// Emits `<!--weave:s-->...<!--/weave:s-->` markers on the server so the
/// browser hydrates the active branch in place and swaps branches reactively.
#[allow(non_snake_case)]
pub fn Show(props: ShowProps) -> View {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let body = if props.when.value {
            props.children
        } else {
            props.fallback.evaluate()
        };
        View::Show(ShowView {
            body: Box::new(body),
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        View::Show(ShowView {
            when: props.when.eval,
            then: ShowBranch::Static(Box::new(props.children)),
            fallback: props.fallback.branch,
        })
    }
}

/// Functional helper for [`Show`] where both `then` and `fallback` are view factories.
///
/// Unlike `<Show>...</Show>` whose children are built once, a factory branch is
/// rebuilt in a fresh reactive scope each time `when` toggles to it, and its
/// scope and event listeners are disposed when it toggles away.
pub fn show<W, T, TV, F>(when: W, then: T, fallback: F) -> View
where
    W: Into<Condition>,
    T: Fn() -> TV + 'static,
    TV: IntoView,
    F: Into<ShowFallback>,
{
    let condition = when.into();
    let fallback = fallback.into();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let body = if condition.value {
            then().into_view()
        } else {
            fallback.evaluate()
        };
        View::Show(ShowView {
            body: Box::new(body),
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        View::Show(ShowView {
            when: condition.eval,
            then: ShowBranch::Factory(Box::new(move || then().into_view())),
            fallback: fallback.branch,
        })
    }
}

/// An iterable source of items for [`For`].
pub struct ForEach<T> {
    #[cfg(not(target_arch = "wasm32"))]
    items: Vec<T>,
    #[cfg(target_arch = "wasm32")]
    each: Box<dyn Fn() -> Vec<T>>,
}

impl<T, I, F> From<F> for ForEach<T>
where
    F: Fn() -> I + 'static,
    I: IntoIterator<Item = T>,
{
    fn from(f: F) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                items: f().into_iter().collect(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                each: Box::new(move || f().into_iter().collect()),
            }
        }
    }
}

impl<T: Clone + 'static> From<ReadSignal<Vec<T>>> for ForEach<T> {
    fn from(signal: ReadSignal<Vec<T>>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                items: signal.get(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                each: Box::new(move || signal.get()),
            }
        }
    }
}

/// Key extraction function for [`For`].
pub struct ForKey<T> {
    key: Box<dyn Fn(&T) -> String>,
}

impl<T, K, F> From<F> for ForKey<T>
where
    F: Fn(&T) -> K + 'static,
    K: Display,
{
    fn from(f: F) -> Self {
        Self {
            key: Box::new(move |item| f(item).to_string()),
        }
    }
}

/// Per-item view builder for [`For`].
pub struct ForChildren<T> {
    render: Box<dyn Fn(T) -> View>,
}

impl<T, V, F> From<F> for ForChildren<T>
where
    F: Fn(T) -> V + 'static,
    V: IntoView,
{
    fn from(f: F) -> Self {
        Self {
            render: Box::new(move |item| f(item).into_view()),
        }
    }
}

/// One keyed item produced by [`ForView`] in the browser.
#[cfg(target_arch = "wasm32")]
pub(crate) struct ForItem {
    pub(crate) key: String,
    pub(crate) render: Box<dyn FnOnce() -> View>,
}

/// The payload of [`View::For`].
#[cfg(not(target_arch = "wasm32"))]
pub struct ForView {
    pub(crate) items: Vec<(String, View)>,
}

/// The payload of [`View::For`].
#[cfg(target_arch = "wasm32")]
pub struct ForView {
    pub(crate) each: Box<dyn Fn() -> Vec<ForItem>>,
}

/// The arguments of [`For`].
///
/// Use in `view!` as `<For each=move || items.get() key=|item| item.id children=|item| view! { ... }/>`.
pub struct ForProps<T> {
    /// Closure or signal returning the current list of items.
    pub each: ForEach<T>,
    /// Closure returning a stable `Display` key for each item.
    pub key: ForKey<T>,
    /// Closure rendering one item into a [`View`].
    pub children: ForChildren<T>,
}

/// Renders a keyed reactive list.
///
/// Emits `<!--weave:f--><!--weave:k:<key>-->...<!--/weave:k--><!--/weave:f-->`
/// markers on the server so the browser hydrates items in place and reconciles
/// additions, removals and reorders by key without rebuilding unchanged nodes.
#[allow(non_snake_case)]
pub fn For<T: 'static>(props: ForProps<T>) -> View {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let items = props
            .each
            .items
            .into_iter()
            .map(|item| {
                let key = (props.key.key)(&item);
                let view = (props.children.render)(item);
                (key, view)
            })
            .collect();
        View::For(ForView { items })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let each = props.each.each;
        let key_fn = props.key.key;
        let render_fn = std::rc::Rc::new(props.children.render);
        View::For(ForView {
            each: Box::new(move || {
                each()
                    .into_iter()
                    .map(|item| {
                        let key = key_fn(&item);
                        let render_fn = std::rc::Rc::clone(&render_fn);
                        ForItem {
                            key,
                            render: Box::new(move || render_fn(item)),
                        }
                    })
                    .collect()
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use weave_reactive::{ReadSignal, effect, signal};

    use super::{
        Condition, For, ForEach, ForProps, Show, ShowFallback, ShowProps, set_if_changed, show,
    };
    use crate::into_view::IntoView;
    use crate::render::render;
    use crate::view::el;

    #[test]
    fn condition_and_show_fallback_conversions_and_show_helper() {
        let (flag, _) = signal(true);
        let cond = Condition::from(flag);
        assert!(cond.value);

        let v_show_true = show(true, || "yes", || "no");
        assert!(render(v_show_true).html.contains("yes"));

        let v_show_false = show(false, || "yes", ShowFallback::from("fallback-str"));
        assert!(render(v_show_false).html.contains("fallback-str"));

        let v_owned = Show(ShowProps {
            when: Condition::from(false),
            fallback: ShowFallback::from(String::from("fallback-owned")),
            children: "hidden".into_view(),
        });
        assert!(render(v_owned).html.contains("fallback-owned"));

        let v_elem = Show(ShowProps {
            when: Condition::from(false),
            fallback: ShowFallback::from(el("em").child("elem")),
            children: "hidden".into_view(),
        });
        assert!(render(v_elem).html.contains("<em>elem</em>"));

        let v_unit = Show(ShowProps {
            when: Condition::from(false),
            fallback: ShowFallback::from(()),
            children: "hidden".into_view(),
        });
        assert!(!render(v_unit).html.contains("hidden"));
    }

    #[test]
    fn for_each_accepts_read_signal_of_vec() {
        let (items, _) = signal(vec!["a", "b"]);
        let list = For(ForProps {
            each: ForEach::from(items),
            key: (|item: &&'static str| (*item).to_owned()).into(),
            children: (|item: ReadSignal<&'static str>| el("li").child(item)).into(),
        });
        let html = render(list).html;
        assert!(html.contains("<li>a</li>"));
        assert!(html.contains("<li>b</li>"));
    }

    #[test]
    fn an_item_signal_is_written_only_for_a_new_value() {
        let (read, write) = signal(1);
        let runs = Rc::new(Cell::new(0));
        let count = Rc::clone(&runs);
        effect(move || {
            read.get();
            count.set(count.get() + 1);
        });
        set_if_changed(read, write, 1);
        assert_eq!(runs.get(), 1, "an equal value was written");
        set_if_changed(read, write, 2);
        assert_eq!((runs.get(), read.get()), (2, 2));
    }
}
