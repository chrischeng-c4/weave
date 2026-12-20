//! Head management: a page adds elements to the `<head>` of the document.

use std::borrow::Cow;

use crate::view::{AttrValue, Element, View};

/// The arguments of [`Head`].
pub struct HeadProps {
    /// The elements for the `<head>` of the document.
    pub children: View,
}

/// Puts its children into the `<head>` of the document, not at its own place.
///
/// A page, a layout or a component uses it: `<Head><title>"About"</title></Head>`.
/// An element replaces an element of the same kind that came before it:
/// `<title>`, `<base>`, `<meta>` with the same `name`, `property` or
/// `http-equiv`, `<meta charset>`, `<link rel="canonical">` and
/// `<link rel="alternate">` with the same `hreflang`, `type` and `media`. A
/// `<meta property="og:locale:alternate">` is kept by its `content`, because a
/// page has one for each language. All other elements are added.
///
/// `<meta name="theme-color">` can be there one time for each `media`, for
/// example one for the light and one for the dark scheme. Write them together,
/// in one `Head` or in the `<head>` of the layout: the elements of a later
/// `Head` with a `theme-color` take the place of all the earlier ones.
///
/// An `<html>` element in it gives its attributes to the `<html>` element of
/// the document, for example `<html lang="de"/>`.
///
/// The document must have a `<head>` element, usually from the root layout.
/// Inside an island it does nothing.
#[allow(non_snake_case)]
pub fn Head(props: HeadProps) -> View {
    View::Head(vec![props.children])
}

/// Takes every [`Head`] out of `view` and returns their children in the order
/// of the document. It does not look inside an island.
pub fn take_head(view: &mut View) -> Vec<View> {
    let mut found = Vec::new();
    take(view, &mut found);
    found
}

fn take(view: &mut View, found: &mut Vec<View>) {
    match view {
        View::Head(children) => {
            found.append(children);
            *view = View::Empty;
        }
        View::Element(element) => {
            for child in &mut element.children {
                take(child, found);
            }
        }
        View::Fragment(children) => {
            for child in children {
                take(child, found);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        View::Show(show) => {
            take(&mut show.body, found);
        }
        #[cfg(not(target_arch = "wasm32"))]
        View::For(list) => {
            for (_, child) in &mut list.items {
                take(child, found);
            }
        }
        #[cfg(target_arch = "wasm32")]
        View::Show(_) | View::For(_) => {}
        // A `Head` of the content is removed when the content arrives.
        #[cfg(not(target_arch = "wasm32"))]
        View::Suspense(node) => {
            if let crate::suspense::State::Waiting { fallback, .. } = &mut node.state {
                take(fallback, found);
            }
        }
        View::Empty | View::Text(_) | View::Dynamic(_) | View::Island(_) => {}
    }
}

/// Writes the items of `views` to `out` without the fragments around them.
pub(crate) fn flatten(views: Vec<View>, out: &mut Vec<View>) {
    for view in views {
        match view {
            View::Empty => {}
            View::Fragment(children) | View::Head(children) => flatten(children, out),
            other => out.push(other),
        }
    }
}

/// Takes the `<html>` elements out of `items` and returns their attributes.
pub(crate) fn html_attrs(items: &mut Vec<View>) -> Vec<(Cow<'static, str>, AttrValue)> {
    let mut attrs = Vec::new();
    for item in std::mem::take(items) {
        match item {
            View::Element(element) if element.tag == "html" => attrs.extend(element.attrs),
            other => items.push(other),
        }
    }
    attrs
}

/// Sets `attrs` on `element`. An attribute replaces one with the same name.
pub(crate) fn set_attrs(element: &mut Element, attrs: Vec<(Cow<'static, str>, AttrValue)>) {
    for (name, value) in attrs {
        element.attrs.retain(|(existing, _)| *existing != name);
        element.attrs.push((name, value));
    }
}

fn attr<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    element.attrs.iter().find_map(|(key, value)| match value {
        AttrValue::Text(text) if key == name => Some(text.as_ref()),
        _ => None,
    })
}

/// The key of each `<meta name="theme-color">`, see [`unique`].
const THEME_COLOR: &str = "meta name theme-color";

/// The identity of an element that the document can have only one time.
fn key(view: &View) -> Option<String> {
    let View::Element(element) = view else {
        return None;
    };
    match element.tag.as_ref() {
        "title" => Some("title".to_owned()),
        "base" => Some("base".to_owned()),
        "meta" => {
            if element.attrs.iter().any(|(name, _)| name == "charset") {
                return Some("meta charset".to_owned());
            }
            // Open Graph has one `og:locale:alternate` for each language.
            if attr(element, "property") == Some("og:locale:alternate") {
                let locale = attr(element, "content").unwrap_or_default();
                return Some(format!("meta property og:locale:alternate {locale}"));
            }
            if attr(element, "name").is_some_and(|name| name.eq_ignore_ascii_case("theme-color")) {
                return Some(THEME_COLOR.to_owned());
            }
            ["name", "property", "http-equiv"]
                .iter()
                .find_map(|name| Some(format!("meta {name} {}", attr(element, name)?)))
        }
        "link" => {
            let rel = attr(element, "rel")?;
            if rel.eq_ignore_ascii_case("canonical") {
                return Some("link canonical".to_owned());
            }
            if !rel.eq_ignore_ascii_case("alternate") {
                return None;
            }
            // One URL for each language. A feed has a `type`, so it does not
            // take the place of a page.
            let language = attr(element, "hreflang")?.to_ascii_lowercase();
            let kind = attr(element, "type").unwrap_or_default();
            let media = attr(element, "media").unwrap_or_default();
            Some(format!("link alternate {language} {kind} {media}"))
        }
        _ => None,
    }
}

/// The kind of an element that a default of the server gives way to: see
/// [`add_defaults`].
#[cfg(not(target_arch = "wasm32"))]
fn kind(view: &View) -> Option<&'static str> {
    let View::Element(element) = view else {
        return None;
    };
    match element.tag.as_ref() {
        "meta" => attr(element, "name")?
            .eq_ignore_ascii_case("theme-color")
            .then_some("theme-color"),
        "link" => attr(element, "rel")?
            .split_ascii_whitespace()
            .find_map(|rel| {
                if rel.eq_ignore_ascii_case("manifest") {
                    Some("manifest")
                } else {
                    (rel.eq_ignore_ascii_case("apple-touch-icon")
                        || rel.eq_ignore_ascii_case("apple-touch-icon-precomposed"))
                    .then_some("apple-touch-icon")
                }
            }),
        _ => None,
    }
}

/// Adds each default whose kind no item has. So an element of the app wins,
/// also one element against two defaults.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn add_defaults(items: &mut Vec<View>, defaults: Vec<View>) {
    let present: Vec<&str> = items.iter().filter_map(kind).collect();
    items.extend(
        defaults
            .into_iter()
            .filter(|default| kind(default).is_none_or(|kind| !present.contains(&kind))),
    );
}

/// The `media` of an element, empty when it has none.
fn media(view: &View) -> &str {
    let View::Element(element) = view else {
        return "";
    };
    attr(element, "media").unwrap_or_default()
}

/// Keeps the last item for each key, at the place of the first one. So
/// `<meta charset>` of the layout stays first, and the `<title>` of a page
/// takes the place of the `<title>` of the layout.
///
/// Each item of `sources` is the `<head>` as written, or one `Head`. The
/// `theme-color` elements stay together: the last source that has one gives all
/// of them, one for each `media`. A browser takes the first that matches, so one
/// of an earlier source must not stay.
pub(crate) fn unique(sources: Vec<Vec<View>>) -> Vec<View> {
    let mut keys: Vec<Option<String>> = Vec::new();
    // More than one element only for `theme-color`.
    let mut kept: Vec<Vec<View>> = Vec::new();
    // The source that gave the `theme-color` elements.
    let mut colors_from = None;
    for (source, items) in sources.into_iter().enumerate() {
        for item in items {
            let key = key(&item);
            let color = key.as_deref() == Some(THEME_COLOR);
            let earlier = key
                .as_ref()
                .and_then(|key| keys.iter().position(|other| other.as_ref() == Some(key)));
            match earlier {
                Some(index) if color && colors_from == Some(source) => {
                    let colors = &mut kept[index];
                    match colors.iter_mut().find(|other| media(other) == media(&item)) {
                        Some(other) => *other = item,
                        None => colors.push(item),
                    }
                }
                Some(index) => kept[index] = vec![item],
                None => {
                    keys.push(key);
                    kept.push(vec![item]);
                }
            }
            if color {
                colors_from = Some(source);
            }
        }
    }
    kept.into_iter().flatten().collect()
}
