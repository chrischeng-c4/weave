//! Reactive Material 3 tooltip state controller with hover/focus delay,
//! viewport collision placement, and Escape layer isolation.

use std::{cell::RefCell, rc::Rc};

use surface::Rect;
use surface_material::{
    TooltipInput, TooltipPlacement, TooltipSide, TooltipState as RawTooltipState, TooltipUpdate,
    place_tooltip,
};
use weave_desktop::{Action, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

/// `Copy` reactive controller around [`surface_material::TooltipState`].
///
/// Tracks the active tooltip anchor and persistence state in `weave-reactive`
/// signals so views rebuild automatically whenever hover/focus/touch
/// transitions open, replace, or dismiss a tooltip. Call [`Self::dismiss`] on
/// `Escape` before dismissing an underlying modal dialog to enforce Escape
/// layer isolation.
#[derive(Clone, Copy)]
pub struct TooltipState {
    raw: ReadSignal<Rc<RefCell<RawTooltipState>>>,
    active: (ReadSignal<Option<String>>, WriteSignal<Option<String>>),
    persistent: (ReadSignal<bool>, WriteSignal<bool>),
}

impl Default for TooltipState {
    fn default() -> Self {
        Self::new()
    }
}

impl TooltipState {
    /// Create a fresh reactive tooltip controller.
    pub fn new() -> Self {
        Self {
            raw: signal(Rc::new(RefCell::new(RawTooltipState::default()))).0,
            active: signal(None),
            persistent: signal(false),
        }
    }

    /// Stable ID of the currently visible tooltip anchor, if any.
    ///
    /// Reading this inside a view function subscribes to tooltip visibility
    /// transitions.
    pub fn active(&self) -> Option<String> {
        self.active.0.get()
    }

    /// Whether `anchor_id` currently owns the visible tooltip.
    pub fn is_active(&self, anchor_id: &str) -> bool {
        self.active.0.with(|id| id.as_deref() == Some(anchor_id))
    }

    /// Whether the visible tooltip is persistent (stays open until dismissed or
    /// replaced). Reading this subscribes to persistence transitions.
    pub fn is_persistent(&self) -> bool {
        self.persistent.0.get()
    }

    /// Open a tooltip immediately for `anchor` (e.g. keyboard focus or trigger
    /// activation).
    pub fn activate(&self, anchor: &str) {
        self.raw
            .with_untracked(|raw| raw.borrow_mut().activate(anchor));
        self.sync();
    }

    /// Open a persistent tooltip for `anchor` that remains visible until
    /// explicitly dismissed or replaced.
    pub fn activate_persistent(&self, anchor: &str) {
        self.raw
            .with_untracked(|raw| raw.borrow_mut().activate_persistent(anchor));
        self.sync();
    }

    /// Dismiss the active tooltip or cancel a pending hover delay.
    ///
    /// Returns `true` if a tooltip or pending hover was dismissed (consume the
    /// `Escape` key instead of closing an underlying dialog).
    pub fn dismiss(&self) -> bool {
        let dismissed = self.raw.with_untracked(|raw| raw.borrow_mut().dismiss());
        self.sync();
        dismissed
    }

    /// Build an [`Action`] that dismisses the active tooltip.
    pub fn dismiss_action(&self) -> Action {
        let state = *self;
        action(move || {
            state.dismiss();
        })
    }

    /// Advance hover, focus, and touch timing from the current frame input.
    pub fn update(&self, input: TooltipInput<'_>) -> TooltipUpdate {
        let update = self
            .raw
            .with_untracked(|raw| raw.borrow_mut().update(input));
        if update.changed {
            self.sync();
        }
        update
    }

    /// Compute viewport-clamped tooltip bounds with automatic `Above <-> Below`
    /// collision flipping.
    pub fn place(
        &self,
        anchor: Rect,
        popup_size: (f32, f32),
        viewport: Rect,
        preferred: TooltipSide,
    ) -> Option<TooltipPlacement> {
        place_tooltip(anchor, popup_size, viewport, preferred)
    }

    fn sync(&self) {
        let (next_active, next_persistent) = self.raw.with_untracked(|raw| {
            let state = raw.borrow();
            (state.active().map(str::to_owned), state.is_persistent())
        });
        if self.active.0.with_untracked(|cur| *cur != next_active) {
            self.active.1.set(next_active);
        }
        if self
            .persistent
            .0
            .with_untracked(|cur| *cur != next_persistent)
        {
            self.persistent.1.set(next_persistent);
        }
    }
}
