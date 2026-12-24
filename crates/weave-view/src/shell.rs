//! What the renderer notes about the shell of a page, which is all around its
//! `<main data-weave-shell="name">` (ADR 0031). The server makes the frame of
//! the page from it.

/// The attribute that names the shell.
const NAME: &str = "data-weave-shell";

/// An attribute of an element as it is in the HTML, without escapes.
pub(crate) type Attr = (String, String);

/// The shell of a page, and what its region has.
#[derive(Clone, Default)]
#[doc(hidden)]
pub struct Shell {
    /// The marked `<main>`, when the page has one.
    pub region: Option<Region>,
    /// The attributes of each `<html>` and `<body>`.
    pub document: Vec<Tag>,
    /// The elements that a swap of the region cannot change, in their order.
    pub fixed: Vec<Tag>,
    /// The number of `data-weave-shell` at a place where it does nothing.
    pub misplaced: usize,
    /// A `<main>` outside of an island and a boundary was there.
    main_seen: bool,
    in_region: bool,
    in_boundary: bool,
}

/// The marked `<main>`.
#[derive(Clone)]
#[doc(hidden)]
pub struct Region {
    /// The name of the shell.
    pub name: String,
    /// The byte position in the HTML after `<main`, for more attributes.
    pub at: usize,
    /// The first element in it that a swap would show wrong: `style` or
    /// `script`.
    pub unfit: Option<&'static str>,
}

/// An element: its name in lower case, its attributes sorted by name, and its
/// text.
#[derive(Clone)]
#[doc(hidden)]
pub struct Tag {
    pub name: &'static str,
    pub attrs: Vec<Attr>,
    pub text: String,
}

impl Tag {
    /// As the browser reads it: the first attribute of a name counts, and the
    /// case of the name does not.
    fn new(name: &'static str, attrs: Vec<Attr>, text: &str) -> Self {
        let mut attrs: Vec<Attr> = attrs
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        // The sort is stable, so the first of a name stays the first.
        attrs.sort_by(|(one, _), (two, _)| one.cmp(two));
        attrs.dedup_by(|(later, _), (first, _)| later == first);
        Self {
            name,
            attrs,
            text: text.to_owned(),
        }
    }
}

/// The elements that [`Shell`] looks at.
const NOTED: &[&str] = &[
    "html", "body", "base", "meta", "link", "style", "script", "main",
];

/// The name of the element when [`Shell`] looks at it.
pub(crate) fn noted(tag: &str) -> Option<&'static str> {
    NOTED
        .iter()
        .find(|name| tag.eq_ignore_ascii_case(name))
        .copied()
}

fn value<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(other, _)| other.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

impl Shell {
    /// Notes a start tag. `at` is the byte position after its name. Gives
    /// whether the element is the region: then call [`Shell::close_region`] at
    /// its end.
    pub(crate) fn open(
        &mut self,
        name: &'static str,
        attrs: &mut Vec<Attr>,
        at: usize,
        in_island: bool,
    ) -> bool {
        match name {
            "html" | "body" => {
                let tag = Tag::new(name, std::mem::take(attrs), "");
                self.document.push(tag);
            }
            "base" => self.fix(name, attrs, ""),
            "meta" if value(attrs, "http-equiv").is_some() => self.fix(name, attrs, ""),
            "link" if !self.in_region && is_stylesheet(attrs) => self.fix(name, attrs, ""),
            "main" => {
                // One in an island or a boundary does not count: whether it is in
                // the first part depends on the speed of the server.
                let counts = !in_island && !self.in_boundary;
                let first = counts && !self.main_seen;
                self.main_seen |= counts;
                let Some(shell) = value(attrs, NAME) else {
                    return false;
                };
                if !first {
                    self.misplaced += 1;
                    return false;
                }
                self.region = Some(Region {
                    name: shell.to_owned(),
                    at,
                    unfit: None,
                });
                self.in_region = true;
                return true;
            }
            _ => {}
        }
        false
    }

    pub(crate) fn close_region(&mut self) {
        self.in_region = false;
    }

    /// Notes a `<style>` with a text, or a script that runs.
    pub(crate) fn code(&mut self, name: &'static str, attrs: &mut Vec<Attr>, text: &str) {
        match &mut self.region {
            Some(region) if self.in_region => {
                region.unfit.get_or_insert(name);
            }
            _ => self.fix(name, attrs, text),
        }
    }

    fn fix(&mut self, name: &'static str, attrs: &mut Vec<Attr>, text: &str) {
        self.fixed.push(Tag::new(name, std::mem::take(attrs), text));
    }

    /// Says that a boundary starts or ends. Gives the value of before.
    pub(crate) fn set_in_boundary(&mut self, inside: bool) -> bool {
        std::mem::replace(&mut self.in_boundary, inside)
    }

    /// Follows a text of `length` bytes that was put at `position`.
    pub(crate) fn inserted(&mut self, position: usize, length: usize) {
        if let Some(region) = &mut self.region
            && region.at > position
        {
            region.at += length;
        }
    }
}

fn is_stylesheet(attrs: &[Attr]) -> bool {
    value(attrs, "rel").is_some_and(|rel| {
        rel.split_ascii_whitespace()
            .any(|kind| kind.eq_ignore_ascii_case("stylesheet"))
    })
}
