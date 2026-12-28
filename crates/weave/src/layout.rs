//! Layouts that wrap a page view, optionally with the request (ADR 0040).

use std::sync::Arc;

use weave_view::View;

use crate::page::PageRequest;

/// A layout function for [`crate::App::layout_with`] and
/// [`crate::App::page_with`].
///
/// Both `fn(View) -> View` and `fn(View, &PageRequest) -> View` convert into a
/// `Layout` through [`IntoLayout`].
#[derive(Clone)]
pub struct Layout(LayoutFn);

type ViewLayoutFn = Arc<dyn Fn(View) -> View + Send + Sync>;
type RequestLayoutFn = Arc<dyn Fn(View, &PageRequest) -> View + Send + Sync>;

#[derive(Clone)]
enum LayoutFn {
    View(ViewLayoutFn),
    WithRequest(RequestLayoutFn),
}

impl Layout {
    /// Wraps `view` using this layout and `request`.
    pub(crate) fn apply(&self, view: View, request: &PageRequest) -> View {
        match &self.0 {
            LayoutFn::View(layout) => layout(view),
            LayoutFn::WithRequest(layout) => layout(view, request),
        }
    }
}

/// Converts a layout function into a [`Layout`].
///
/// The two supported forms are `fn(View) -> View` and
/// `fn(View, &PageRequest) -> View`. A closure with written parameter types
/// also works.
///
/// Do not implement this trait in an app: future versions may add methods to
/// it.
#[diagnostic::on_unimplemented(
    message = "a layout must be `fn(View) -> View` or `fn(View, &PageRequest) -> View`",
    label = "expected `fn(View) -> View` or `fn(View, &PageRequest) -> View`"
)]
pub trait IntoLayout<Marker> {
    /// Converts this layout function into a [`Layout`].
    fn into_layout(self) -> Layout;
}

impl<F> IntoLayout<()> for F
where
    F: Fn(View) -> View + Send + Sync + 'static,
{
    fn into_layout(self) -> Layout {
        Layout(LayoutFn::View(Arc::new(self)))
    }
}

impl<F> IntoLayout<(PageRequest,)> for F
where
    F: Fn(View, &PageRequest) -> View + Send + Sync + 'static,
{
    fn into_layout(self) -> Layout {
        Layout(LayoutFn::WithRequest(Arc::new(self)))
    }
}

impl IntoLayout<Layout> for Layout {
    fn into_layout(self) -> Layout {
        self
    }
}
