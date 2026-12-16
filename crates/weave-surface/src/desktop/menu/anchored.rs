//! Reactive trigger-anchored desktop menu controller backed by `place_menu`.

use std::{cell::RefCell, rc::Rc};

use surface::Rect;
use surface_app::{NodeGeometry, View};
use surface_material::{
    CommandMenuEntry, Density, MenuAnchor, MenuAtOptions, MenuLayout, MenuTypeahead,
    SharedMenuTypeahead, Theme, place_menu, shape::LayoutDirection,
};
use surface_material_tokens::components::{divider as divider_tok, menu as menu_tok};
use weave_desktop::{Action, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

use super::{MenuEntry, context_menu_with_typeahead_state};

const SEPARATOR_TOTAL_HEIGHT: f32 = 2. * menu_tok::CONTAINER_PADDING_BLOCK + divider_tok::THICKNESS;
const POINT_ANCHOR_VERTICAL_OFFSET: f32 = 1. + menu_tok::ANCHOR_OFFSET;

type AnchorSignal = (
    ReadSignal<Option<MenuAnchor>>,
    WriteSignal<Option<MenuAnchor>>,
);
type DensitySignal = (ReadSignal<Option<Density>>, WriteSignal<Option<Density>>);
type NonReactive<T> = ReadSignal<T>;

/// Reactive state controller for a trigger-anchored desktop menu.
///
/// Feed trigger bounds from [`weave_desktop::Setup::node_geometry_changed`]
/// into [`Self::update_from_geometry`]; when open, [`Self::render`] places the
/// menu via [`place_menu`] with automatic `Below <-> Above` and
/// `Trailing <-> Leading` viewport collision flipping, viewport height clamping
/// with scrolling, live 500 ms multi-character typeahead, and focus restoration
/// back to `trigger_id`.
#[derive(Clone, Copy)]
pub struct MenuController {
    open: (ReadSignal<bool>, WriteSignal<bool>),
    anchor: AnchorSignal,
    density: DensitySignal,
    typeahead: NonReactive<SharedMenuTypeahead>,
    last_typeahead: NonReactive<Rc<RefCell<Option<String>>>>,
}

impl Default for MenuController {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuController {
    /// Create a closed trigger-anchored menu controller.
    pub fn new() -> Self {
        Self {
            open: signal(false),
            anchor: signal(None),
            density: signal(None),
            typeahead: signal(MenuTypeahead::shared()).0,
            last_typeahead: signal(Rc::new(RefCell::new(None))).0,
        }
    }

    /// Open the anchored menu and start a fresh typeahead buffer.
    pub fn open(&self) {
        self.reset_typeahead();
        self.open.1.set(true);
    }

    /// Close the anchored menu and clear any in-flight typeahead buffer.
    pub fn close(&self) {
        self.typeahead
            .with_untracked(|state| state.borrow_mut().reset());
        self.open.1.set(false);
    }

    /// Toggle open/closed state.
    pub fn toggle(&self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    /// Whether the anchored menu is currently open.
    pub fn is_open(&self) -> bool {
        self.open.0.get()
    }

    /// Override the theme's [`Density`] for this anchored menu (`None` inherits).
    pub fn set_density(&self, density: Option<Density>) {
        self.density.1.set(density);
    }

    /// Configured per-menu [`Density`] override, if any.
    pub fn density(&self) -> Option<Density> {
        self.density.0.get()
    }

    /// Set the trigger [`MenuAnchor`] directly.
    pub fn set_anchor(&self, anchor: Option<MenuAnchor>) {
        self.anchor.1.set(anchor);
    }

    /// Set the trigger anchor from explicit `trigger` and `viewport` rectangles.
    pub fn set_anchor_rect(&self, trigger: Rect, viewport: Rect) {
        self.set_anchor(MenuAnchor::from_rect(trigger, viewport));
    }

    /// Update the trigger anchor from a post-layout [`NodeGeometry`].
    ///
    /// Returns `true` when the resolved anchor changed while open (suitable as
    /// the return value of [`weave_desktop::Setup::node_geometry_changed`]).
    pub fn update_from_geometry(&self, geometry: NodeGeometry) -> bool {
        let next = MenuAnchor::from_node_geometry(geometry);
        let changed = self.anchor.0.get() != next;
        if changed {
            self.anchor.1.set(next);
        }
        changed && self.is_open()
    }

    /// Current trigger [`MenuAnchor`], if measured.
    pub fn anchor(&self) -> Option<MenuAnchor> {
        self.anchor.0.get()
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

    /// Build an [`Action`] that toggles this menu.
    pub fn toggle_action(&self) -> Action {
        let controller = *self;
        action(move || controller.toggle())
    }

    /// Build an [`Action`] that closes this menu.
    pub fn dismiss_action(&self) -> Action {
        let controller = *self;
        action(move || controller.close())
    }

    /// Compute the resolved [`MenuLayout`] (`Below`, `Above`, `Trailing`, or
    /// `Leading`) for `entries` against the current trigger anchor using the
    /// effective [`Density`].
    pub fn resolve_layout<'a>(
        &self,
        theme: &Theme,
        preferred_width: f32,
        entries: &[MenuEntry<'a>],
        direction: LayoutDirection,
    ) -> Option<MenuLayout> {
        let anchor = self.anchor.0.get()?;
        let effective = theme.effective_density(self.density.0.get());
        let height = estimated_menu_height(effective, entries);
        place_menu(anchor, (preferred_width, height.max(1.)), direction)
    }

    /// Render the anchored menu overlay when open (LTR direction).
    pub fn render<'a>(
        &self,
        theme: &Theme,
        id: &'a str,
        name: &'a str,
        trigger_id: &'a str,
        preferred_width: f32,
        entries: impl IntoIterator<Item = MenuEntry<'a>>,
    ) -> Option<View<Action>> {
        self.render_with_direction(
            theme,
            id,
            name,
            trigger_id,
            preferred_width,
            LayoutDirection::LeftToRight,
            entries,
        )
    }

    /// Render the anchored menu overlay when open with explicit [`LayoutDirection`].
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_direction<'a>(
        &self,
        theme: &Theme,
        id: &'a str,
        name: &'a str,
        trigger_id: &'a str,
        preferred_width: f32,
        direction: LayoutDirection,
        entries: impl IntoIterator<Item = MenuEntry<'a>>,
    ) -> Option<View<Action>> {
        if !self.open.0.get() {
            return None;
        }
        let entries: Vec<MenuEntry<'a>> = entries.into_iter().collect();
        let override_density = self.density.0.get();
        let effective_density = theme.effective_density(override_density);
        let mut options = if let Some(anchor) = self.anchor.0.get() {
            let desired_height = estimated_menu_height(effective_density, &entries);
            let viewport_w = anchor.viewport.x + anchor.viewport.width;
            let viewport_h = anchor.viewport.y + anchor.viewport.height;
            if let Some(layout) =
                place_menu(anchor, (preferred_width, desired_height.max(1.)), direction)
            {
                let px = match direction {
                    LayoutDirection::LeftToRight => layout.bounds.x,
                    LayoutDirection::RightToLeft => layout.bounds.x + layout.bounds.width - 1.,
                };
                let py = (layout.bounds.y - POINT_ANCHOR_VERTICAL_OFFSET).max(0.);
                let bounded_h = if layout.bounds.y <= menu_tok::SAFE_VIEWPORT_INSET + 0.5 {
                    (layout.bounds.y + layout.bounds.height + menu_tok::SAFE_VIEWPORT_INSET)
                        .min(viewport_h)
                } else {
                    viewport_h
                };
                MenuAtOptions::new(id, name, (px, py))
                    .with_viewport(viewport_w, bounded_h)
                    .with_preferred_width(layout.bounds.width)
            } else {
                MenuAtOptions::new(
                    id,
                    name,
                    (menu_tok::SAFE_VIEWPORT_INSET, menu_tok::SAFE_VIEWPORT_INSET),
                )
                .with_viewport(viewport_w, viewport_h)
                .with_preferred_width(preferred_width)
            }
        } else {
            MenuAtOptions::new(
                id,
                name,
                (menu_tok::SAFE_VIEWPORT_INSET, menu_tok::SAFE_VIEWPORT_INSET),
            )
            .with_preferred_width(preferred_width)
        };
        if let Some(density) = override_density {
            options = options.with_density(density);
        }
        options = options
            .with_direction(direction)
            .with_restore_focus_to(trigger_id);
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

    fn reset_typeahead(&self) {
        self.typeahead
            .with_untracked(|state| state.borrow_mut().reset());
        self.last_typeahead
            .with_untracked(|target| *target.borrow_mut() = None);
    }
}

fn estimated_menu_height(density: Density, entries: &[MenuEntry<'_>]) -> f32 {
    let item_height = density.scale_height(menu_tok::ITEM_HEIGHT, menu_tok::MIN_VISUAL_HEIGHT);
    let outer_padding = density.scale_padding(
        menu_tok::CONTAINER_PADDING_BLOCK,
        menu_tok::MIN_CONTAINER_PADDING_BLOCK,
    );
    2. * outer_padding
        + entries
            .iter()
            .map(|entry| match entry {
                CommandMenuEntry::Item(_) => item_height,
                CommandMenuEntry::Separator { .. } => SEPARATOR_TOTAL_HEIGHT,
            })
            .sum::<f32>()
}
