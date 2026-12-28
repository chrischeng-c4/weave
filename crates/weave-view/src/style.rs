//! The classes of component styles (ADR 0023). `styles!` makes them.
//!
//! A class in an attribute loads its file. On the server the renderer collects
//! the files of what it writes. In the browser the file is added to the page
//! when it does not have it.

use std::borrow::Cow;
#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::fmt;

use crate::into_view::IntoAttr;
use crate::view::AttrValue;

/// One CSS file that `styles!` read, with its classes renamed.
#[derive(Debug, PartialEq, Eq)]
pub struct StyleSheet {
    id: &'static str,
    css: &'static str,
}

impl StyleSheet {
    #[doc(hidden)]
    #[must_use]
    pub const fn __new(id: &'static str, css: &'static str) -> Self {
        Self { id, css }
    }

    /// The suffix of the classes of the file.
    #[must_use]
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// The text of the file, as a page has it.
    #[must_use]
    pub fn css(&self) -> &'static str {
        self.css
    }
}

/// A class of a component style, for `class=` of `view!`.
///
/// To render it is to use its file. Its text, from [`fmt::Display`], is the
/// name with the suffix, and does not load the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    name: &'static str,
    sheet: &'static StyleSheet,
}

impl Class {
    #[doc(hidden)]
    #[must_use]
    pub const fn __new(name: &'static str, sheet: &'static StyleSheet) -> Self {
        Self { name, sheet }
    }

    pub(crate) fn load(&self) {
        load(self.sheet);
    }
}

impl fmt::Display for Class {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.name)
    }
}

/// Classes and plain text for one `class` attribute. `class=[a, "b"]` in
/// `view!` makes one.
#[derive(Clone, Debug, Default)]
pub struct ClassList {
    names: Vec<Cow<'static, str>>,
    sheets: Vec<&'static StyleSheet>,
}

impl ClassList {
    /// An empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a class, text, another list, or an `Option` of one of these.
    #[must_use]
    pub fn with(mut self, item: impl IntoClass) -> Self {
        item.add_to(&mut self);
        self
    }

    fn name(&mut self, name: Cow<'static, str>) {
        if !name.is_empty() {
            self.names.push(name);
        }
    }

    pub(crate) fn load(&self) {
        for sheet in &self.sheets {
            load(sheet);
        }
    }
}

impl fmt::Display for ClassList {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, name) in self.names.iter().enumerate() {
            if index > 0 {
                out.write_str(" ")?;
            }
            out.write_str(name)?;
        }
        Ok(())
    }
}

/// What [`ClassList::with`] takes.
pub trait IntoClass {
    /// Adds the value to the list.
    fn add_to(self, list: &mut ClassList);
}

impl IntoClass for Class {
    fn add_to(self, list: &mut ClassList) {
        list.name(Cow::Borrowed(self.name));
        list.sheets.push(self.sheet);
    }
}

impl IntoClass for ClassList {
    fn add_to(self, list: &mut ClassList) {
        list.names.extend(self.names);
        list.sheets.extend(self.sheets);
    }
}

impl IntoClass for &str {
    fn add_to(self, list: &mut ClassList) {
        list.name(Cow::Owned(self.to_owned()));
    }
}

impl IntoClass for String {
    fn add_to(self, list: &mut ClassList) {
        list.name(Cow::Owned(self));
    }
}

impl<T: IntoClass> IntoClass for Option<T> {
    fn add_to(self, list: &mut ClassList) {
        if let Some(item) = self {
            item.add_to(list);
        }
    }
}

// On the server the renderer runs the function of a `Dynamic` value, so the
// file is recorded only when the attribute is written.
#[cfg(not(target_arch = "wasm32"))]
impl IntoAttr for Class {
    fn into_attr(self) -> AttrValue {
        AttrValue::Dynamic(Box::new(move || {
            self.load();
            self.name.to_owned()
        }))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl IntoAttr for ClassList {
    fn into_attr(self) -> AttrValue {
        AttrValue::Dynamic(Box::new(move || {
            self.load();
            self.to_string()
        }))
    }
}

#[cfg(target_arch = "wasm32")]
impl IntoAttr for Class {
    fn into_attr(self) -> AttrValue {
        self.load();
        AttrValue::Text(Cow::Borrowed(self.name))
    }
}

#[cfg(target_arch = "wasm32")]
impl IntoAttr for ClassList {
    fn into_attr(self) -> AttrValue {
        self.load();
        AttrValue::Text(Cow::Owned(self.to_string()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// The files of the attribute that the renderer writes now.
    static USED: RefCell<Vec<&'static StyleSheet>> = const { RefCell::new(Vec::new()) };
}

#[cfg(not(target_arch = "wasm32"))]
fn load(sheet: &'static StyleSheet) {
    USED.with(|used| used.borrow_mut().push(sheet));
}

/// Moves the recorded files to `into`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn take_used(into: &mut Vec<&'static StyleSheet>) {
    USED.with(|used| into.append(&mut used.borrow_mut()));
}

/// Clears any recorded files without allocating.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn clear_used() {
    USED.with(|used| used.borrow_mut().clear());
}

/// Adds the file to the page, when it does not have it. `window.__weaveCss`
/// holds the ids, as for the scripts of weave.
#[cfg(target_arch = "wasm32")]
fn load(sheet: &'static StyleSheet) {
    use js_sys::{Array, Object, Reflect};

    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let name = "__weaveCss".into();
    let mut known = Reflect::get(&window, &name).unwrap_or_default();
    if !known.is_object() {
        known = Object::new().into();
        let _ = Reflect::set(&window, &name, &known);
    }
    let id = sheet.id.into();
    let in_page = format!("style[data-weave-css=\"{}\"]", sheet.id);
    if Reflect::get(&known, &id).is_ok_and(|found| found.is_truthy()) {
        return;
    }
    // The next class of the file does not search the page again.
    if matches!(document.query_selector(&in_page), Ok(Some(_))) {
        let _ = Reflect::set(&known, &id, &true.into());
        return;
    }
    let Ok(added) = web_sys::CssStyleSheet::new() else {
        return;
    };
    if added.replace_sync(sheet.css).is_err() {
        return;
    }
    let adopted = "adoptedStyleSheets".into();
    let Ok(sheets) = Reflect::get(&document, &adopted) else {
        return;
    };
    if !sheets.is_object() {
        return;
    }
    let sheets = Array::from(&sheets);
    sheets.push(&added);
    // Only an added sheet has its id recorded.
    if Reflect::set(&document, &adopted, &sheets).is_ok_and(|set| set) {
        let _ = Reflect::set(&known, &id, &true.into());
    }
}
