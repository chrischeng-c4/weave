//! Conversions into views and attribute values.

use std::any::{Any, TypeId};
use std::borrow::Cow;
use std::fmt::Display;

use weave_reactive::ReadSignal;

use crate::style::{Class, ClassList};
use crate::view::{AttrValue, Element, View};

/// A value that can be a child in `view!`.
pub trait IntoView {
    /// Makes the view.
    fn into_view(self) -> View;
}

/// A value that can be an attribute value in `view!`.
pub trait IntoAttr {
    /// Makes the attribute value.
    fn into_attr(self) -> AttrValue;
}

impl IntoView for View {
    fn into_view(self) -> View {
        self
    }
}

impl IntoView for Element {
    fn into_view(self) -> View {
        View::Element(self)
    }
}

impl IntoView for () {
    fn into_view(self) -> View {
        View::Empty
    }
}

impl<V: IntoView> IntoView for Option<V> {
    fn into_view(self) -> View {
        self.map_or(View::Empty, IntoView::into_view)
    }
}

impl<V: IntoView> IntoView for Vec<V> {
    fn into_view(self) -> View {
        View::Fragment(self.into_iter().map(IntoView::into_view).collect())
    }
}

impl IntoView for &str {
    fn into_view(self) -> View {
        View::Text(Cow::Owned(self.to_owned()))
    }
}

impl IntoView for String {
    fn into_view(self) -> View {
        View::Text(Cow::Owned(self))
    }
}

impl IntoView for Cow<'static, str> {
    fn into_view(self) -> View {
        View::Text(self)
    }
}

impl IntoAttr for AttrValue {
    fn into_attr(self) -> AttrValue {
        self
    }
}

impl IntoAttr for bool {
    fn into_attr(self) -> AttrValue {
        AttrValue::Flag(self)
    }
}

impl IntoAttr for &str {
    fn into_attr(self) -> AttrValue {
        AttrValue::Text(Cow::Owned(self.to_owned()))
    }
}

impl IntoAttr for String {
    fn into_attr(self) -> AttrValue {
        AttrValue::Text(Cow::Owned(self))
    }
}

impl IntoAttr for Cow<'static, str> {
    fn into_attr(self) -> AttrValue {
        AttrValue::Text(self)
    }
}

macro_rules! display_values {
    ($($ty:ty),* $(,)?) => {$(
        impl IntoView for $ty {
            fn into_view(self) -> View {
                View::Text(Cow::Owned(self.to_string()))
            }
        }

        impl IntoAttr for $ty {
            fn into_attr(self) -> AttrValue {
                AttrValue::Text(Cow::Owned(self.to_string()))
            }
        }
    )*};
}

display_values!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, char
);

impl IntoView for bool {
    fn into_view(self) -> View {
        View::Text(Cow::Borrowed(if self { "true" } else { "false" }))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::borrow::Cow;

    use weave_reactive::signal;

    use super::{IntoAttr as _, IntoView as _};
    use crate::view::{AttrValue, View, el};

    #[test]
    fn converts_primitives_collections_cow_and_signals() {
        assert!(matches!(().into_view(), View::Empty));
        assert!(matches!(el("div").into_view(), View::Element(_)));
        assert!(matches!(Cow::Borrowed("hi").into_view(), View::Text(_)));
        assert!(matches!(
            true.into_view(),
            View::Text(Cow::Borrowed("true"))
        ));
        assert!(matches!(
            false.into_view(),
            View::Text(Cow::Borrowed("false"))
        ));
        assert!(matches!(vec!["a", "b"].into_view(), View::Fragment(_)));
        assert!(matches!(Some("x").into_view(), View::Text(_)));
        assert!(matches!(None::<&str>.into_view(), View::Empty));

        assert!(matches!(
            AttrValue::Flag(true).into_attr(),
            AttrValue::Flag(true)
        ));
        assert!(matches!(
            Cow::Borrowed("cls").into_attr(),
            AttrValue::Text(_)
        ));
        assert!(matches!(42_i32.into_view(), View::Text(_)));
        assert!(matches!(42_u64.into_attr(), AttrValue::Text(_)));
        assert!(matches!(1.5_f64.into_view(), View::Text(_)));
        assert!(matches!('z'.into_attr(), AttrValue::Text(_)));

        let (read, _) = signal(7_u32);
        assert!(matches!(read.into_view(), View::Text(_)));
        assert!(matches!(read.into_attr(), AttrValue::Text(_)));
        let (flag, _) = signal(true);
        assert!(matches!(flag.into_attr(), AttrValue::Flag(true)));
    }
}

// A signal is reactive text: `{count}` shows the value and follows it.
// On the server (`not(wasm32)`), views are rendered once synchronously, so
// signals and closures are evaluated eagerly into static `Send` text/flag
// values rather than boxing thread-local `!Send` signal handles into `View`.

#[cfg(not(target_arch = "wasm32"))]
impl<T: Display + 'static> IntoView for ReadSignal<T> {
    fn into_view(self) -> View {
        View::Text(Cow::Owned(self.with(ToString::to_string)))
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: Display + 'static> IntoView for ReadSignal<T> {
    fn into_view(self) -> View {
        View::Dynamic(Box::new(move || self.with(ToString::to_string)))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T: Display + 'static> IntoAttr for ReadSignal<T> {
    fn into_attr(self) -> AttrValue {
        if is_bool::<T>() {
            AttrValue::Flag(self.with(as_bool))
        } else {
            AttrValue::Text(Cow::Owned(self.with(ToString::to_string)))
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: Display + 'static> IntoAttr for ReadSignal<T> {
    fn into_attr(self) -> AttrValue {
        if is_bool::<T>() {
            AttrValue::DynamicFlag(Box::new(move || self.with(as_bool)))
        } else {
            AttrValue::Dynamic(Box::new(move || self.with(ToString::to_string)))
        }
    }
}

// A reactive value of type `bool` is a boolean attribute, as a plain `bool`
// is. `bool` is `Display`, so a separate impl would overlap the impls for
// `Display` values. The type is checked when the attribute is made instead.

fn is_bool<T: 'static>() -> bool {
    TypeId::of::<T>() == TypeId::of::<bool>()
}

fn as_bool<T: 'static>(value: &T) -> bool {
    (value as &dyn Any)
        .downcast_ref::<bool>()
        .copied()
        .unwrap_or(false)
}

#[cfg(not(target_arch = "wasm32"))]
fn reactive_attr<T: Display + 'static>(f: impl Fn() -> T + 'static) -> AttrValue {
    let value = f();
    let any = &value as &dyn Any;
    if is_bool::<T>() {
        AttrValue::Flag(as_bool(&value))
    } else if let Some(class) = any.downcast_ref::<Class>() {
        class.into_attr()
    } else if let Some(list) = any.downcast_ref::<ClassList>() {
        list.clone().into_attr()
    } else {
        AttrValue::Text(Cow::Owned(value.to_string()))
    }
}

#[cfg(target_arch = "wasm32")]
fn reactive_attr<T: Display + 'static>(f: impl Fn() -> T + 'static) -> AttrValue {
    if is_bool::<T>() {
        AttrValue::DynamicFlag(Box::new(move || as_bool(&f())))
    } else if TypeId::of::<T>() == TypeId::of::<Class>()
        || TypeId::of::<T>() == TypeId::of::<ClassList>()
    {
        // A class can appear only now: its file comes with it.
        AttrValue::Dynamic(Box::new(move || {
            let value = f();
            let any = &value as &dyn Any;
            if let Some(class) = any.downcast_ref::<Class>() {
                class.load();
            } else if let Some(list) = any.downcast_ref::<ClassList>() {
                list.load();
            }
            value.to_string()
        }))
    } else {
        AttrValue::Dynamic(Box::new(move || f().to_string()))
    }
}

// A closure is reactive text: `{move || count.get() * 2}`.
// On the server it is evaluated once into `View::Text`, keeping `View: Send`
// even when the closure captures thread-local `!Send` signals.

#[cfg(not(target_arch = "wasm32"))]
impl<F, T> IntoView for F
where
    F: Fn() -> T + 'static,
    T: Display,
{
    fn into_view(self) -> View {
        View::Text(Cow::Owned(self().to_string()))
    }
}

#[cfg(target_arch = "wasm32")]
impl<F, T> IntoView for F
where
    F: Fn() -> T + 'static,
    T: Display,
{
    fn into_view(self) -> View {
        View::Dynamic(Box::new(move || self().to_string()))
    }
}

impl<F, T> IntoAttr for F
where
    F: Fn() -> T + 'static,
    T: Display + 'static,
{
    fn into_attr(self) -> AttrValue {
        reactive_attr(self)
    }
}
