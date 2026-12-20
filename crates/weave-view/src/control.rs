//! Reactive control flow: conditional rendering ([`Show`]) and keyed lists ([`For`]).

#[cfg(target_arch = "wasm32")]
use std::any::Any;
use std::cell::Cell;
use std::fmt::Display;
use std::rc::Rc;

use weave_reactive::ReadSignal;
#[cfg(any(test, target_arch = "wasm32"))]
use weave_reactive::WriteSignal;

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
///
/// It gets a signal of the item. A new value under the same key is written to
/// that signal, and the item is not built again.
pub struct ForChildren<T> {
    render: Box<dyn Fn(ReadSignal<T>) -> View>,
}

impl<T, V, F> From<F> for ForChildren<T>
where
    F: Fn(ReadSignal<T>) -> V + 'static,
    V: IntoView,
{
    fn from(f: F) -> Self {
        Self {
            render: Box::new(move |item| f(item).into_view()),
        }
    }
}

/// One keyed item produced by [`ForView`] in the browser. The value is of the
/// item type of the list, which only the functions of the [`ForView`] know.
#[cfg(target_arch = "wasm32")]
pub(crate) struct ForItem {
    pub(crate) key: String,
    pub(crate) value: Box<dyn Any>,
}

/// Builds the view of an item.
#[cfg(target_arch = "wasm32")]
pub(crate) type ItemRender = Box<dyn FnOnce() -> View>;

/// Gives a new value to an item that was built.
#[cfg(target_arch = "wasm32")]
pub(crate) type ItemUpdate = Box<dyn Fn(Box<dyn Any>)>;

/// Makes the signal of an item from its first value. The current owner gets the
/// signal; the render function builds the view that reads it.
#[cfg(target_arch = "wasm32")]
pub(crate) type ItemMount = Box<dyn Fn(Box<dyn Any>) -> (ItemRender, ItemUpdate)>;

/// Writes `next` to the signal of an item, only when it is a new value.
#[cfg(any(test, target_arch = "wasm32"))]
fn set_if_changed<T: PartialEq + 'static>(read: ReadSignal<T>, write: WriteSignal<T>, next: T) {
    // `eq` is code of the app: it must not subscribe the effect of the list.
    if weave_reactive::untrack(|| read.with_untracked(|current| *current != next)) {
        write.set(next);
    }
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
    pub(crate) mount: ItemMount,
}

/// The arguments of [`For`].
///
/// Use in `view!` as `<For each=move || items.get() key=|item| item.id children=|item| view! { ... }/>`.
pub struct ForProps<T> {
    /// Closure or signal returning the current list of items.
    pub each: ForEach<T>,
    /// Closure returning a stable `Display` key for each item.
    pub key: ForKey<T>,
    /// Closure rendering the signal of one item into a [`View`].
    pub children: ForChildren<T>,
}

/// Makes a signal in a scope of its own with `make`, and gives it to `used`.
///
/// That scope ends with the owner of the list, such as an island, so that the
/// cleanups of the item run when the HTML is written already and can still read
/// the signal. A page or an event handler has no owner: there it ends when
/// `used` returns.
pub(crate) fn in_item_scope<S: 'static, R>(
    make: impl FnOnce() -> S,
    used: impl FnOnce(S) -> R,
) -> R {
    let (made, scope) = weave_reactive::scope(make);
    let scope = Rc::new(Cell::new(Some(scope)));
    let at_end = Rc::clone(&scope);
    // Before the item is built: cleanups run newest first.
    weave_reactive::on_cleanup(move || {
        if let Some(scope) = at_end.take() {
            scope.dispose();
        }
    });
    let result = used(made);
    // Without an owner, `on_cleanup` dropped its function.
    if Rc::strong_count(&scope) == 1
        && let Some(scope) = scope.take()
    {
        scope.dispose();
    }
    result
}

/// Renders a keyed reactive list.
///
/// Emits `<!--weave:f--><!--weave:k:<key>-->...<!--/weave:k--><!--/weave:f-->`
/// markers on the server so the browser hydrates items in place and reconciles
/// additions, removals and reorders by key without rebuilding unchanged nodes.
///
/// `children` gets a signal of the item: an item that stays in the list shows
/// its new value in the same nodes, and the focused item does not move
/// (ADR 0024).
#[allow(non_snake_case)]
pub fn For<T: PartialEq + 'static>(props: ForProps<T>) -> View {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let items = props
            .each
            .items
            .into_iter()
            .map(|item| {
                let key = (props.key.key)(&item);
                // The view is `Send`, so it cannot hold the signal.
                let view = in_item_scope(
                    || weave_reactive::signal(item).0,
                    |read| (props.children.render)(read),
                );
                (key, view)
            })
            .collect();
        View::For(ForView { items })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let each = props.each.each;
        let key_fn = props.key.key;
        let render = Rc::new(props.children.render);
        View::For(ForView {
            each: Box::new(move || {
                each()
                    .into_iter()
                    .map(|item| ForItem {
                        key: key_fn(&item),
                        value: Box::new(item),
                    })
                    .collect()
            }),
            mount: Box::new(move |value| {
                let value = *value.downcast::<T>().expect("a list keeps its item type");
                let (read, write) = weave_reactive::signal(value);
                let update: ItemUpdate = Box::new(move |next: Box<dyn Any>| {
                    let next = *next.downcast::<T>().expect("a list keeps its item type");
                    set_if_changed(read, write, next);
                });
                let render = Rc::clone(&render);
                (Box::new(move || render(read)), update)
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
