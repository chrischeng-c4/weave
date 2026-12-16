//! Reactive point-anchored desktop context menu controller.

use std::{cell::RefCell, rc::Rc};

use surface_app::View;
use surface_material::{MenuAtOptions, MenuTypeahead, SharedMenuTypeahead, Theme};
use weave_desktop::{Action, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

use super::{MenuEntry, context_menu_custom, context_menu_with_typeahead_state};

const DEFAULT_MENU_WIDTH: f32 = 240.;

type OpenSignal = (
    ReadSignal<Option<ContextMenuOpen>>,
    WriteSignal<Option<ContextMenuOpen>>,
);
type ViewportSignal = (
    ReadSignal<Option<(f32, f32)>>,
    WriteSignal<Option<(f32, f32)>>,
);
type NonReactive<T> = ReadSignal<T>;

/// Open state of a point-anchored [`ContextMenuState`].
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuOpen {
    pub position: (f32, f32),
    pub restore_focus_to: Option<String>,
}

/// Reactive state controller for a point-anchored desktop context menu.
///
/// Owns a non-reactive [`SharedMenuTypeahead`] buffer so live multi-character
/// 500 ms keyboard typeahead survives view rebuilds without triggering tracked
/// signal writes on every keystroke.
#[derive(Clone, Copy)]
pub struct ContextMenuState {
    open: OpenSignal,
    viewport: ViewportSignal,
    typeahead: NonReactive<SharedMenuTypeahead>,
    last_typeahead: NonReactive<Rc<RefCell<Option<String>>>>,
}

impl Default for ContextMenuState {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextMenuState {
    /// Create a closed context menu controller backed by `weave-reactive` signals.
    pub fn new() -> Self {
        Self {
            open: signal(None),
            viewport: signal(None),
            typeahead: signal(MenuTypeahead::shared()).0,
            last_typeahead: signal(Rc::new(RefCell::new(None))).0,
        }
    }

    /// Open the menu at logical pointer coordinates `(x, y)`.
    pub fn open_at(&self, position: (f32, f32)) {
        self.reset_typeahead();
        self.open.1.set(Some(ContextMenuOpen {
            position,
            restore_focus_to: None,
        }));
    }

    /// Open the menu at `(x, y)` and restore focus to `restore_focus_to` on dismissal.
    pub fn open_at_with_focus(&self, position: (f32, f32), restore_focus_to: impl Into<String>) {
        self.reset_typeahead();
        self.open.1.set(Some(ContextMenuOpen {
            position,
            restore_focus_to: Some(restore_focus_to.into()),
        }));
    }

    /// Close the context menu and clear any in-flight typeahead prefix.
    pub fn close(&self) {
        self.typeahead
            .with_untracked(|state| state.borrow_mut().reset());
        self.open.1.set(None);
    }

    /// Whether the context menu is currently open.
    pub fn is_open(&self) -> bool {
        self.open.0.with(Option::is_some)
    }

    /// Current pointer coordinates if the menu is open.
    pub fn position(&self) -> Option<(f32, f32)> {
        self.open.0.with(|o| o.as_ref().map(|v| v.position))
    }

    /// Current focus-restoration target ID if configured.
    pub fn restore_focus_to(&self) -> Option<String> {
        self.open
            .0
            .with(|o| o.as_ref().and_then(|v| v.restore_focus_to.clone()))
    }

    /// Update the logical window viewport `(width, height)` used for edge flipping.
    pub fn set_viewport(&self, width: f32, height: f32) {
        self.viewport.1.set(Some((width, height)));
    }

    /// Last reported window viewport size.
    pub fn viewport(&self) -> Option<(f32, f32)> {
        self.viewport.0.get()
    }

    /// Borrow the controller-owned non-reactive [`SharedMenuTypeahead`] handle.
    pub fn typeahead_state(&self) -> SharedMenuTypeahead {
        self.typeahead.get_untracked()
    }

    /// Most recent item ID focused via keyboard typeahead while open (read
    /// non-reactively so typeahead keystrokes never force view rebuilds).
    pub fn last_typeahead_target(&self) -> Option<String> {
        self.last_typeahead
            .with_untracked(|target| target.borrow().clone())
    }

    /// Build an [`Action`] that closes this context menu.
    pub fn dismiss_action(&self) -> Action {
        let controller = *self;
        action(move || controller.close())
    }

    /// Render the context menu at the default width (`240 dp`) when open.
    pub fn render<'a>(
        &self,
        theme: &Theme,
        id: &'a str,
        name: &'a str,
        entries: impl IntoIterator<Item = MenuEntry<'a>>,
    ) -> Option<View<Action>> {
        self.render_with_width(theme, id, name, DEFAULT_MENU_WIDTH, entries)
    }

    /// Render the context menu with an explicit `preferred_width` when open.
    pub fn render_with_width<'a>(
        &self,
        theme: &Theme,
        id: &'a str,
        name: &'a str,
        preferred_width: f32,
        entries: impl IntoIterator<Item = MenuEntry<'a>>,
    ) -> Option<View<Action>> {
        let open = self.open.0.get()?;
        let mut options =
            MenuAtOptions::new(id, name, open.position).with_preferred_width(preferred_width);
        if let Some((w, h)) = self.viewport.0.get() {
            options = options.with_viewport(w, h);
        }
        if let Some(target) = open.restore_focus_to.as_deref() {
            options = options.with_restore_focus_to(target);
        }
        let typeahead = self.typeahead.get_untracked();
        let last = self.last_typeahead.get_untracked();
        Some(context_menu_with_typeahead_state(
            theme,
            options,
            entries,
            &typeahead,
            move |focused| {
                let last = Rc::clone(&last);
                let focused = focused.to_owned();
                action(move || {
                    *last.borrow_mut() = Some(focused.clone());
                })
            },
            self.dismiss_action(),
        ))
    }

    /// Render a custom-content point-anchored menu via [`Theme::menu_at_with_options`].
    pub fn render_custom(
        &self,
        theme: &Theme,
        id: &str,
        name: &str,
        preferred_width: f32,
        items: impl IntoIterator<Item = View<Action>>,
    ) -> Option<View<Action>> {
        let open = self.open.0.get()?;
        let mut options =
            MenuAtOptions::new(id, name, open.position).with_preferred_width(preferred_width);
        if let Some((w, h)) = self.viewport.0.get() {
            options = options.with_viewport(w, h);
        }
        if let Some(target) = open.restore_focus_to.as_deref() {
            options = options.with_restore_focus_to(target);
        }
        Some(context_menu_custom(
            theme,
            options,
            items,
            self.dismiss_action(),
        ))
    }

    fn reset_typeahead(&self) {
        self.typeahead
            .with_untracked(|state| state.borrow_mut().reset());
        self.last_typeahead
            .with_untracked(|target| *target.borrow_mut() = None);
    }
}
