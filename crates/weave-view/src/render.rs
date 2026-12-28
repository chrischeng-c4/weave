//! The server renderer: a view tree to an HTML string.

use std::borrow::Cow;
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::escape;
use crate::head;
#[cfg(not(target_arch = "wasm32"))]
use crate::into_view::IntoView;
#[cfg(not(target_arch = "wasm32"))]
use crate::shell::{self, Shell};
#[cfg(not(target_arch = "wasm32"))]
use crate::style::{self, StyleSheet};
#[cfg(not(target_arch = "wasm32"))]
use crate::suspense::{FAILED, content_of};
use crate::view::{AttrValue, Element, View};

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static IN_ISLAND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the server renderer is inside an island now. `asset` of weave gives
/// the plain name there, as the browser does.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn in_island() -> bool {
    IN_ISLAND.get()
}

/// Sets [`in_island`] until it is dropped, also by a panic.
#[cfg(not(target_arch = "wasm32"))]
struct InIsland(bool);

#[cfg(not(target_arch = "wasm32"))]
impl InIsland {
    fn enter() -> Self {
        Self(IN_ISLAND.replace(true))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for InIsland {
    fn drop(&mut self) {
        IN_ISLAND.set(self.0);
    }
}

/// Clears recorded component styles when dropped before they are taken,
/// including during a panic unwind.
#[cfg(not(target_arch = "wasm32"))]
struct ClearUsed(bool);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for ClearUsed {
    fn drop(&mut self) {
        if self.0 {
            style::clear_used();
        }
    }
}

/// Disposes an island's reactive scope when dropped, including during a panic
/// unwind.
#[cfg(not(target_arch = "wasm32"))]
struct Dispose(Option<weave_reactive::Scope>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Dispose {
    fn drop(&mut self) {
        let Some(scope) = self.0.take() else {
            return;
        };
        if std::thread::panicking() {
            let _ = catch_unwind(AssertUnwindSafe(|| scope.dispose()));
        } else {
            scope.dispose();
        }
    }
}

/// Runs an island's body inside its own reactive scope and disposes the scope
/// on exit or unwind.
fn write_island_body(body: impl FnOnce() -> View, state: &mut State<'_>, text: Text) {
    #[cfg(target_arch = "wasm32")]
    {
        let (body, scope) = weave_reactive::scope(body);
        write(body, state, text);
        scope.dispose();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Make the scope and its guard before running `body`, so a panic inside
        // `body` still disposes the scope.
        let ((), scope) = weave_reactive::scope(|| {});
        let _scope = Dispose(Some(scope));
        let body = _scope
            .0
            .as_ref()
            .expect("scope exists until drop")
            .with(body);
        write(body, state, text);
    }
}

/// Elements that have no content and no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The result of [`render`].
#[non_exhaustive]
pub struct Rendered {
    /// The HTML.
    pub html: String,
    /// The number of islands in the HTML. The server adds the script only when it is not zero.
    pub islands: usize,
    /// The text of each `<script>` that the browser runs from the page: no
    /// `src`, and a JavaScript type, `module`, `importmap` or
    /// `speculationrules`. It is the text as it is in [`Rendered::html`]. A
    /// content security policy needs a hash of each one.
    pub scripts: Vec<String>,
    /// The text of each `<style>`, as it is in [`Rendered::html`].
    pub styles: Vec<String>,
    /// The byte position of the `</head>` of the first `<head>` element in
    /// [`Rendered::html`], when there is one.
    pub head_end: Option<usize>,
    /// The byte position of the `</body>` of the last `<body>` element in
    /// [`Rendered::html`], when there is one.
    pub body_end: Option<usize>,
    /// The files of the component styles of the classes in [`Rendered::html`],
    /// each one time, ordered by [`StyleSheet::id`]. The HTML has no `<style>`
    /// of them: a server of weave adds them. The browser has no such field: there
    /// a class brings its file itself.
    #[cfg(not(target_arch = "wasm32"))]
    pub sheets: Vec<&'static StyleSheet>,
}

/// Renders a view to HTML.
///
/// Each island runs in its own reactive scope, and the scope is disposed when
/// the island is written. The function is synchronous, so a signal never
/// crosses an `.await`.
///
/// The children of each [`crate::Head`] go into the `<head>` element, in the
/// order of the document.
pub fn render(mut view: View) -> Rendered {
    let head = head::take_head(&mut view);
    render_with_head(view, head)
}

/// Renders a view to HTML, with `head` as more children of its `<head>`
/// element. A later item of `head` wins over an earlier item of the same kind.
/// Each item is what one [`crate::Head`] has: its `theme-color` elements take
/// the place of all those of the items before it.
/// A [`crate::Head`] that is still in `view` is not written.
pub fn render_with_head(view: View, head: Vec<View>) -> Rendered {
    render_document(view, head, false)
}

/// Like [`render_with_head`], but `<weave-island>` has no `style` attribute.
/// The document then needs the CSS rule `weave-island{display:contents}`, for
/// a content security policy that does not allow `style` attributes.
pub fn render_with_head_bare_islands(view: View, head: Vec<View>) -> Rendered {
    render_document(view, head, true)
}

fn render_document(view: View, head: Vec<View>, bare_islands: bool) -> Rendered {
    render_state(view, head, Vec::new(), bare_islands, None, None).0
}

/// A boundary whose content is not ready: the page has its fallback.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct Boundary {
    /// The `data-weave-id` of its `<weave-suspense>`.
    pub id: String,
    pub future: crate::suspense::ContentFuture,
    pub error: Option<Box<View>>,
}

/// The result of [`render_streamed`].
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct Streamed {
    pub rendered: Rendered,
    pub waiting: Vec<Boundary>,
    /// The number of `<weave-suspense>` elements.
    pub wrappers: usize,
    /// The number of boundaries at a place that holds none.
    pub dropped: usize,
    /// The messages for the log of the server.
    pub messages: Vec<String>,
    pub shell: Shell,
}

/// Like [`render_with_head`], and gives the boundaries that wait. Each of
/// `defaults` also goes into `<head>`, unless an element of its kind is there:
/// the manifest link, `theme-color` and `apple-touch-icon`. `id` makes the ID
/// of each boundary. With `bare`, islands and boundaries have no `style`
/// attribute.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn render_streamed(
    view: View,
    head: Vec<View>,
    defaults: Vec<View>,
    bare: bool,
    id: &mut dyn FnMut() -> String,
) -> Streamed {
    streamed(render_state(view, head, defaults, bare, Some(id), None))
}

/// Like [`render_streamed`], for the content of one late part. When `content`
/// panics while it is written, `error` takes its place.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn render_part(
    content: View,
    error: Option<Box<View>>,
    bare: bool,
    id: &mut dyn FnMut() -> String,
) -> Streamed {
    streamed(render_state(
        content,
        Vec::new(),
        Vec::new(),
        bare,
        Some(id),
        Some(error),
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn streamed((rendered, boundaries): (Rendered, Boundaries<'_>)) -> Streamed {
    Streamed {
        rendered,
        waiting: boundaries.waiting,
        wrappers: boundaries.wrappers,
        dropped: boundaries.dropped,
        messages: boundaries.messages,
        shell: boundaries.shell,
    }
}

/// Writes the marker before the item of a list with `key`.
fn open_item(key: &str, state: &mut State<'_>) {
    if state.allow_markers {
        state.rendered.html.push_str("<!--weave:k:");
        escape::comment_key(key, &mut state.rendered.html);
        state.rendered.html.push_str("-->");
    }
    state.prev_was_text = false;
}

/// Writes the marker after the item of a list.
fn close_item(state: &mut State<'_>) {
    if state.allow_markers {
        state.rendered.html.push_str("<!--/weave:k-->");
    }
}

/// What the renderer holds for the boundaries, and for the frame of the page.
#[derive(Default)]
struct Boundaries<'a> {
    /// `None` without a server: a fallback then has no ID.
    id: Option<&'a mut dyn FnMut() -> String>,
    #[cfg(not(target_arch = "wasm32"))]
    waiting: Vec<Boundary>,
    wrappers: usize,
    dropped: usize,
    #[cfg(not(target_arch = "wasm32"))]
    messages: Vec<String>,
    in_fallback: bool,
    in_head: bool,
    #[cfg(not(target_arch = "wasm32"))]
    shell: Shell,
}

fn render_state<'a>(
    view: View,
    head: Vec<View>,
    defaults: Vec<View>,
    bare_islands: bool,
    id: Option<&'a mut dyn FnMut() -> String>,
    // `Some` when `view` is the content of a boundary, with its `error`.
    part: Option<Option<Box<View>>>,
) -> (Rendered, Boundaries<'a>) {
    weave_reactive::with_shared_scope(|| {
        // Each item is kept apart: `head::unique` needs the source.
        let mut sources: Vec<Vec<View>> = head
            .into_iter()
            .map(|item| {
                let mut items = Vec::new();
                head::flatten(vec![item], &mut items);
                items
            })
            .collect();
        let mut state = State {
            html_attrs: Some(sources.iter_mut().flat_map(head::html_attrs).collect()),
            head: Some(sources),
            defaults,
            in_island: false,
            bare_islands,
            prev_was_text: false,
            allow_markers: true,
            boundaries: Boundaries {
                id,
                ..Boundaries::default()
            },
            rendered: Rendered {
                html: String::new(),
                islands: 0,
                scripts: Vec::new(),
                styles: Vec::new(),
                head_end: None,
                body_end: None,
                #[cfg(not(target_arch = "wasm32"))]
                sheets: Vec::new(),
            },
        };
        // A class outside a renderer can leave a file behind.
        #[cfg(not(target_arch = "wasm32"))]
        style::clear_used();
        match part {
            #[cfg(not(target_arch = "wasm32"))]
            Some(error) => {
                state.boundaries.shell.set_in_boundary(true);
                write_content(view, error, &mut state, Text::Escaped);
            }
            _ => write(view, &mut state, Text::Escaped),
        }
        // Only the server collects files. The sort would add to the browser package.
        #[cfg(not(target_arch = "wasm32"))]
        {
            state.rendered.sheets.sort_by_key(|sheet| sheet.id());
            state.rendered.sheets.dedup_by_key(|sheet| sheet.id());
        }
        (state.rendered, state.boundaries)
    })
}

/// What the renderer holds while it writes.
struct State<'a> {
    boundaries: Boundaries<'a>,
    rendered: Rendered,
    /// The attributes for the first `<html>` element. `None` after it.
    html_attrs: Option<Vec<(Cow<'static, str>, AttrValue)>>,
    /// The items for the first `<head>` element, by source. `None` after it.
    head: Option<Vec<Vec<View>>>,
    /// What the first `<head>` element gets when it has none of the kind.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    defaults: Vec<View>,
    /// True while writing inside a `<weave-island>`.
    in_island: bool,
    /// True when `<weave-island>` gets no `style` attribute.
    bare_islands: bool,
    /// True when the immediately preceding sibling node emitted text.
    prev_was_text: bool,
    /// False inside raw/RCDATA elements (`textarea`, `title`, `script`, `style`)
    /// where HTML comments are parsed as literal text.
    allow_markers: bool,
}

/// How the renderer writes the text of an element.
#[derive(Clone, Copy)]
enum Text {
    Escaped,
    /// `<style>`: as it is.
    Raw,
    /// `<script>`: as it is, but the text cannot close the element.
    Script,
}

fn write(view: View, state: &mut State<'_>, text: Text) {
    match view {
        #[cfg(not(target_arch = "wasm32"))]
        View::Suspense(node) => write_boundary(node, state, text),
        View::Empty | View::Head(_) => {}
        View::Text(content) => {
            if state.in_island && state.allow_markers && state.prev_was_text {
                state.rendered.html.push_str("<!--weave:t-->");
            }
            write_text(&content, &mut state.rendered, text);
            state.prev_was_text = true;
        }
        View::Dynamic(content) => {
            if state.in_island && state.allow_markers && state.prev_was_text {
                state.rendered.html.push_str("<!--weave:t-->");
            }
            write_text(&content(), &mut state.rendered, text);
            state.prev_was_text = true;
        }
        View::Element(element) => {
            state.prev_was_text = false;
            write_element(element, state);
            state.prev_was_text = false;
        }
        View::Fragment(children) => {
            for child in children {
                write(child, state, text);
            }
        }
        View::Island(island) => {
            if state.in_island {
                // An island inside an island renders inline without a nested
                // `<weave-island>` wrapper, matching browser behaviour.
                write_island_body(island.body, state, text);
            } else {
                state.prev_was_text = false;
                let out = &mut state.rendered;
                out.islands += 1;
                out.html.push_str("<weave-island");
                if !state.bare_islands {
                    out.html.push_str(" style=\"display:contents\"");
                }
                out.html.push_str(" data-name=\"");
                escape::attr(island.name, &mut out.html);
                out.html.push_str("\" data-props=\"");
                escape::attr(&island.props, &mut out.html);
                out.html.push_str("\">");
                state.in_island = true;
                state.prev_was_text = false;
                #[cfg(not(target_arch = "wasm32"))]
                let _inside = InIsland::enter();
                write_island_body(island.body, state, Text::Escaped);
                state.in_island = false;
                state.prev_was_text = false;
                state.rendered.html.push_str("</weave-island>");
            }
        }
        View::Show(show) => {
            state.prev_was_text = false;
            if state.allow_markers {
                state.rendered.html.push_str("<!--weave:s-->");
            }
            #[cfg(not(target_arch = "wasm32"))]
            let branch = *show.body;
            #[cfg(target_arch = "wasm32")]
            let branch = {
                let chosen = if (show.when)() {
                    show.then
                } else {
                    show.fallback
                };
                match chosen {
                    crate::control::ShowBranch::Factory(build) => build(),
                    crate::control::ShowBranch::Static(view) => *view,
                }
            };
            state.prev_was_text = false;
            write(branch, state, text);
            if state.allow_markers {
                state.rendered.html.push_str("<!--/weave:s-->");
            }
            state.prev_was_text = false;
        }
        View::For(list) => {
            state.prev_was_text = false;
            if state.allow_markers {
                state.rendered.html.push_str("<!--weave:f-->");
            }
            #[cfg(not(target_arch = "wasm32"))]
            for (key, item_view) in list.items {
                open_item(&key, state);
                write(item_view, state, text);
                close_item(state);
            }
            // In the browser the items are built here, and their signals
            // live while they are written.
            #[cfg(target_arch = "wasm32")]
            for item in (list.each)() {
                open_item(&item.key, state);
                crate::control::in_item_scope(
                    || (list.mount)(item.value).0,
                    |build| write(build(), state, text),
                );
                close_item(state);
            }
            if state.allow_markers {
                state.rendered.html.push_str("<!--/weave:f-->");
            }
            state.prev_was_text = false;
        }
    }
}

/// Whether a content security policy checks a `<script>` of this `type`.
/// A data block, for example `application/ld+json`, does not run.
fn is_script_type(kind: &str) -> bool {
    let kind = kind.trim_ascii().to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "" | "module"
            | "importmap"
            | "speculationrules"
            | "text/javascript"
            | "application/javascript"
            | "application/ecmascript"
            | "application/x-javascript"
            | "application/x-ecmascript"
            | "text/ecmascript"
            | "text/jscript"
            | "text/livescript"
            | "text/x-javascript"
            | "text/x-ecmascript"
    )
}

fn write_text(content: &str, out: &mut Rendered, text: Text) {
    match text {
        Text::Escaped => escape::text(content, &mut out.html),
        Text::Raw => out.html.push_str(content),
        // The browser ends a script at `</script`, also inside a string. `<\/`
        // is the same text for JavaScript and for JSON, and it does not end
        // the element. So data in `<script type="application/ld+json">`
        // cannot add markup to the page.
        Text::Script => out.html.push_str(&content.replace("</", "<\\/")),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_boundary(node: crate::suspense::SuspenseView, state: &mut State<'_>, text: Text) {
    use crate::suspense::State as Content;

    if state.in_island
        || state.boundaries.in_fallback
        || state.boundaries.in_head
        || !state.allow_markers
    {
        // No wrapper: inside an island the browser writes only the fallback.
        match node.state {
            Content::Waiting { fallback, .. } => {
                if !state.boundaries.in_fallback {
                    state.boundaries.dropped += 1;
                }
                write(*fallback, state, text);
            }
            Content::Ready { content, .. } => write(*content, state, text),
        }
        return;
    }
    state.boundaries.wrappers += 1;
    state.prev_was_text = false;
    let id = match &node.state {
        Content::Waiting { .. } => state.boundaries.id.as_mut().map(|id| id()),
        Content::Ready { .. } => None,
    };
    let html = &mut state.rendered.html;
    html.push_str("<weave-suspense");
    if !state.bare_islands {
        html.push_str(" style=\"display:contents\"");
    }
    if let Some(id) = &id {
        html.push_str(" data-weave-id=\"");
        escape::attr(id, html);
        html.push_str("\" aria-busy=\"true\"");
    }
    html.push('>');
    let in_boundary = state.boundaries.shell.set_in_boundary(true);
    match node.state {
        Content::Waiting {
            fallback,
            future,
            error,
        } => {
            state.boundaries.in_fallback = true;
            write(*fallback, state, text);
            state.boundaries.in_fallback = false;
            if let Some(id) = id {
                state
                    .boundaries
                    .waiting
                    .push(Boundary { id, future, error });
            }
        }
        Content::Ready { content, error } => write_content(*content, error, state, text),
    }
    state.boundaries.shell.set_in_boundary(in_boundary);
    state.rendered.html.push_str("</weave-suspense>");
    state.prev_was_text = false;
}

/// What the renderer had before the content of a boundary.
#[cfg(not(target_arch = "wasm32"))]
struct Mark {
    html: usize,
    islands: usize,
    scripts: usize,
    styles: usize,
    sheets: usize,
    head_end: Option<usize>,
    body_end: Option<usize>,
    wrappers: usize,
    waiting: usize,
    dropped: usize,
    in_island: bool,
    in_head: bool,
    in_fallback: bool,
    prev_was_text: bool,
    allow_markers: bool,
    shell: Shell,
}

#[cfg(not(target_arch = "wasm32"))]
impl State<'_> {
    fn mark(&self) -> Mark {
        Mark {
            html: self.rendered.html.len(),
            islands: self.rendered.islands,
            scripts: self.rendered.scripts.len(),
            styles: self.rendered.styles.len(),
            sheets: self.rendered.sheets.len(),
            head_end: self.rendered.head_end,
            body_end: self.rendered.body_end,
            wrappers: self.boundaries.wrappers,
            waiting: self.boundaries.waiting.len(),
            dropped: self.boundaries.dropped,
            in_island: self.in_island,
            in_head: self.boundaries.in_head,
            in_fallback: self.boundaries.in_fallback,
            prev_was_text: self.prev_was_text,
            allow_markers: self.allow_markers,
            shell: self.boundaries.shell.clone(),
        }
    }

    /// Takes back what was written after `mark`.
    fn rewind(&mut self, mark: &Mark) {
        self.rendered.html.truncate(mark.html);
        self.rendered.islands = mark.islands;
        self.rendered.scripts.truncate(mark.scripts);
        self.rendered.styles.truncate(mark.styles);
        self.rendered.sheets.truncate(mark.sheets);
        self.rendered.head_end = mark.head_end;
        self.rendered.body_end = mark.body_end;
        self.boundaries.wrappers = mark.wrappers;
        self.boundaries.waiting.truncate(mark.waiting);
        self.boundaries.dropped = mark.dropped;
        self.in_island = mark.in_island;
        self.boundaries.in_head = mark.in_head;
        self.boundaries.in_fallback = mark.in_fallback;
        self.prev_was_text = mark.prev_was_text;
        self.allow_markers = mark.allow_markers;
        self.boundaries.shell.clone_from(&mark.shell);
    }
}

/// Writes the content of a boundary. When it panics, `error` takes its place,
/// and the built-in text when that panics too.
#[cfg(not(target_arch = "wasm32"))]
fn write_content(content: View, mut error: Option<Box<View>>, state: &mut State<'_>, text: Text) {
    let mark = state.mark();
    if catch_unwind(AssertUnwindSafe(|| write(content, state, text))).is_ok() {
        return;
    }
    state.rewind(&mark);
    let reason = "it panicked while it was written".to_owned();
    let (view, messages) = content_of(&mut error, Err(reason));
    state.boundaries.messages.extend(messages);
    // Nothing waits for a boundary in this view, so it shows its fallback.
    state.boundaries.in_fallback = true;
    if catch_unwind(AssertUnwindSafe(|| write(view, state, text))).is_err() {
        state.rewind(&mark);
        write(FAILED.into_view(), state, text);
    }
    state.boundaries.in_fallback = mark.in_fallback;
}

fn write_element(mut element: Element, state: &mut State<'_>) {
    if !escape::is_name(&element.tag) {
        return;
    }
    if element.tag == "html"
        && let Some(attrs) = state.html_attrs.take()
    {
        head::set_attrs(&mut element, attrs);
    }
    let mut first_head = false;
    if element.tag == "head"
        && let Some(mut sources) = state.head.take()
    {
        first_head = true;
        let mut written = Vec::new();
        head::flatten(std::mem::take(&mut element.children), &mut written);
        sources.insert(0, written);
        element.children = head::unique(sources);
        #[cfg(not(target_arch = "wasm32"))]
        head::add_defaults(&mut element.children, std::mem::take(&mut state.defaults));
    }
    let out = &mut state.rendered;
    let tag = element.tag;
    out.html.push('<');
    out.html.push_str(&tag);
    #[cfg(not(target_arch = "wasm32"))]
    let (noted, after_name, mut written) = (shell::noted(&tag), out.html.len(), Vec::new());
    // For `<script>`: whether the browser takes its code from the page.
    let mut external = false;
    // For the frame: an SVG `<script>` loads its code from `href`.
    #[cfg(not(target_arch = "wasm32"))]
    let mut linked = false;
    let mut runs = true;
    for (name, value) in element.attrs {
        if !escape::is_name(&name) {
            continue;
        }
        let value = match value {
            AttrValue::Flag(false) => continue,
            AttrValue::Flag(true) => None,
            AttrValue::Text(text) => Some(text),
            AttrValue::Dynamic(text) => {
                #[cfg(not(target_arch = "wasm32"))]
                let mut clear = ClearUsed(true);
                let text = text();
                #[cfg(not(target_arch = "wasm32"))]
                {
                    clear.0 = false;
                    style::take_used(&mut out.sheets);
                }
                Some(Cow::Owned(text))
            }
            AttrValue::DynamicFlag(flag) => {
                if !flag() {
                    continue;
                }
                None
            }
        };
        if name.eq_ignore_ascii_case("src") {
            external = true;
        }
        if name.eq_ignore_ascii_case("type") {
            runs = value.as_deref().is_none_or(is_script_type);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if noted.is_some() {
            linked |= ["href", "xlink:href"]
                .iter()
                .any(|link| name.eq_ignore_ascii_case(link));
            written.push((
                name.to_string(),
                value.as_deref().unwrap_or_default().to_owned(),
            ));
        }
        out.html.push(' ');
        out.html.push_str(&name);
        if let Some(value) = value {
            out.html.push_str("=\"");
            escape::attr(&value, &mut out.html);
            out.html.push('"');
        }
    }
    out.html.push('>');
    #[cfg(not(target_arch = "wasm32"))]
    let region = noted.is_some_and(|name| {
        let shell = &mut state.boundaries.shell;
        shell.open(name, &mut written, after_name, state.in_island)
    });
    if VOID.contains(&tag.as_ref()) {
        return;
    }
    let text = match tag.as_ref() {
        "script" => Text::Script,
        "style" => Text::Raw,
        _ => Text::Escaped,
    };
    let prev_allow = state.allow_markers;
    if is_raw_or_rcdata(&tag) {
        state.allow_markers = false;
    }
    state.prev_was_text = false;
    let start = state.rendered.html.len();
    let in_head = state.boundaries.in_head;
    state.boundaries.in_head |= tag.eq_ignore_ascii_case("head");
    for child in element.children {
        write(child, state, text);
    }
    state.boundaries.in_head = in_head;
    state.allow_markers = prev_allow;
    state.prev_was_text = false;
    let out = &mut state.rendered;
    // The parser turns CRLF and CR into LF, then drops one LF right after
    // these start tags. So a text that starts with a line break of any kind
    // needs another LF. The extra LF goes before a CR or CRLF too.
    if ["textarea", "pre", "listing"]
        .iter()
        .any(|name| tag.eq_ignore_ascii_case(name))
        && out.html[start..].starts_with(['\n', '\r'])
    {
        out.html.insert(start, '\n');
        #[cfg(not(target_arch = "wasm32"))]
        state.boundaries.shell.inserted(start, 1);
    }
    let content = &out.html[start..];
    #[cfg(not(target_arch = "wasm32"))]
    match noted {
        Some(name @ "style") if !content.is_empty() => {
            state.boundaries.shell.code(name, &mut written, content);
        }
        Some(name @ "script") if runs && (external || linked || !content.is_empty()) => {
            state.boundaries.shell.code(name, &mut written, content);
        }
        _ if region => state.boundaries.shell.close_region(),
        _ => {}
    }
    if !content.is_empty() {
        match text {
            Text::Script if runs && !external => out.scripts.push(content.to_owned()),
            Text::Raw => out.styles.push(content.to_owned()),
            _ => {}
        }
    }
    if first_head {
        state.rendered.head_end = Some(state.rendered.html.len());
    }
    if tag.eq_ignore_ascii_case("body") {
        state.rendered.body_end = Some(state.rendered.html.len());
    }
    state.rendered.html.push_str("</");
    state.rendered.html.push_str(&tag);
    state.rendered.html.push('>');
}

/// Elements whose content is raw text or RCDATA: HTML comments inside them are
/// parsed as literal characters rather than comment nodes.
fn is_raw_or_rcdata(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("textarea")
        || tag.eq_ignore_ascii_case("title")
        || tag.eq_ignore_ascii_case("script")
        || tag.eq_ignore_ascii_case("style")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::into_view::IntoAttr;
    use crate::island::Island;
    use crate::style::Class;

    static LEAK_SHEET: StyleSheet = StyleSheet::__new("leak0001", ".leak-leak0001 { color: red; }");
    static CLEAN_SHEET: StyleSheet =
        StyleSheet::__new("clean001", ".clean-clean001 { color: blue; }");

    fn load_and_panic() -> AttrValue {
        AttrValue::Dynamic(Box::new(|| {
            Class::__new("leak-leak0001", &LEAK_SHEET).load();
            panic!("dynamic panic after style load");
        }))
    }

    #[test]
    fn panicking_island_restores_in_island_and_disposes_scope() {
        let cleaned = Arc::new(AtomicBool::new(false));
        let cleaned_flag = Arc::clone(&cleaned);
        let view = View::Island(Island {
            name: "Boom",
            props: String::new(),
            body: Box::new(move || {
                weave_reactive::on_cleanup(move || cleaned_flag.store(true, Ordering::SeqCst));
                View::Dynamic(Box::new(|| panic!("island render panic")))
            }),
        });
        let result = catch_unwind(AssertUnwindSafe(|| render(view)));
        assert!(result.is_err());
        assert!(!in_island(), "in_island must be false after island panic");
        assert!(
            cleaned.load(Ordering::SeqCst),
            "island scope must be disposed after render panic"
        );
    }

    #[test]
    fn panicking_dynamic_attr_clears_used_stylesheets() {
        let view = View::Element(Element {
            tag: Cow::Borrowed("p"),
            attrs: vec![(Cow::Borrowed("class"), load_and_panic())],
            children: Vec::new(),
        });
        let result = catch_unwind(AssertUnwindSafe(|| render(view)));
        assert!(result.is_err());
        let mut leftover = Vec::new();
        style::take_used(&mut leftover);
        assert!(
            leftover.is_empty(),
            "style::USED retained sheets after panic: {leftover:?}"
        );
    }

    #[test]
    fn suspense_error_view_does_not_receive_sheet_from_panicking_dynamic_attr() {
        let bad = View::Element(Element {
            tag: Cow::Borrowed("p"),
            attrs: vec![(Cow::Borrowed("class"), load_and_panic())],
            children: Vec::new(),
        });
        let error = View::Element(Element {
            tag: Cow::Borrowed("p"),
            attrs: vec![(
                Cow::Borrowed("class"),
                Class::__new("clean-clean001", &CLEAN_SHEET).into_attr(),
            )],
            children: Vec::new(),
        });
        let view = View::Suspense(crate::suspense::SuspenseView {
            state: crate::suspense::State::Ready {
                content: Box::new(bad),
                error: Some(Box::new(error)),
            },
        });
        let mut next = 0_usize;
        let mut id = move || {
            next += 1;
            format!("b-{next}")
        };
        let streamed = render_streamed(view, Vec::new(), Vec::new(), false, &mut id);
        let ids: Vec<&str> = streamed.rendered.sheets.iter().map(|s| s.id()).collect();
        assert_eq!(ids, vec!["clean001"]);
    }

    struct DropMark(Arc<AtomicBool>);
    impl Drop for DropMark {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn panicking_island_body_releases_its_scope() {
        for nested in [false, true] {
            let cleaned = Arc::new(AtomicBool::new(false));
            let dropped = Arc::new(AtomicBool::new(false));
            let cleaned_flag = Arc::clone(&cleaned);
            let dropped_flag = Arc::clone(&dropped);
            let inner = View::Island(Island {
                name: "BodyBoom",
                props: String::new(),
                body: Box::new(move || {
                    let _ = weave_reactive::signal(DropMark(dropped_flag));
                    weave_reactive::on_cleanup(move || cleaned_flag.store(true, Ordering::SeqCst));
                    panic!("island body panic");
                }),
            });
            let view = if nested {
                View::Island(Island {
                    name: "Outer",
                    props: String::new(),
                    body: Box::new(move || inner),
                })
            } else {
                inner
            };
            let result = catch_unwind(AssertUnwindSafe(|| render(view)));
            assert!(result.is_err(), "nested={nested}");
            assert!(!in_island(), "nested={nested}: in_island must be false");
            assert!(
                cleaned.load(Ordering::SeqCst),
                "nested={nested}: island cleanup must run when body panics"
            );
            assert!(
                dropped.load(Ordering::SeqCst),
                "nested={nested}: island signals must be removed when body panics"
            );
        }
    }

    #[test]
    fn normal_render_disposes_outer_and_nested_island_scopes_once() {
        use std::sync::atomic::AtomicUsize;

        let outer_cleanups = Arc::new(AtomicUsize::new(0));
        let nested_cleanups = Arc::new(AtomicUsize::new(0));
        let outer_dropped = Arc::new(AtomicBool::new(false));
        let nested_dropped = Arc::new(AtomicBool::new(false));
        let oc = Arc::clone(&outer_cleanups);
        let nc = Arc::clone(&nested_cleanups);
        let od = Arc::clone(&outer_dropped);
        let nd = Arc::clone(&nested_dropped);

        let view = View::Island(Island {
            name: "Outer",
            props: String::new(),
            body: Box::new(move || {
                let _ = weave_reactive::signal(DropMark(od));
                weave_reactive::on_cleanup(move || {
                    oc.fetch_add(1, Ordering::SeqCst);
                });
                View::Island(Island {
                    name: "Inner",
                    props: String::new(),
                    body: Box::new(move || {
                        let _ = weave_reactive::signal(DropMark(nd));
                        weave_reactive::on_cleanup(move || {
                            nc.fetch_add(1, Ordering::SeqCst);
                        });
                        View::Text(Cow::Borrowed("ok"))
                    }),
                })
            }),
        });
        let rendered = render(view);
        assert!(rendered.html.contains("ok"), "{}", rendered.html);
        assert_eq!(outer_cleanups.load(Ordering::SeqCst), 1);
        assert_eq!(nested_cleanups.load(Ordering::SeqCst), 1);
        assert!(outer_dropped.load(Ordering::SeqCst));
        assert!(nested_dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn island_cleanup_runs_while_in_island_is_true() {
        for should_panic in [false, true] {
            let saw_in_island = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&saw_in_island);
            let view = View::Island(Island {
                name: "Probe",
                props: String::new(),
                body: Box::new(move || {
                    weave_reactive::on_cleanup(move || {
                        flag.store(in_island(), Ordering::SeqCst);
                    });
                    if should_panic {
                        View::Dynamic(Box::new(|| panic!("render boom")))
                    } else {
                        View::Text(Cow::Borrowed("ok"))
                    }
                }),
            });
            let result = catch_unwind(AssertUnwindSafe(|| render(view)));
            assert_eq!(result.is_err(), should_panic);
            assert!(
                saw_in_island.load(Ordering::SeqCst),
                "should_panic={should_panic}: in_island() must be true during cleanup"
            );
            assert!(
                !in_island(),
                "should_panic={should_panic}: in_island() must be false after render"
            );
        }
    }

    #[test]
    fn style_used_outside_render_does_not_leak_into_next_render() {
        Class::__new("leak-leak0001", &LEAK_SHEET).load();
        let view = View::Element(Element {
            tag: Cow::Borrowed("p"),
            attrs: vec![(
                Cow::Borrowed("class"),
                Class::__new("clean-clean001", &CLEAN_SHEET).into_attr(),
            )],
            children: Vec::new(),
        });
        let rendered = render(view);
        let ids: Vec<&str> = rendered.sheets.iter().map(|s| s.id()).collect();
        assert_eq!(ids, vec!["clean001"]);
    }
}
