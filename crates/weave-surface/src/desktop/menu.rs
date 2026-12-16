//! Material 3 context and anchored menu builders and reactive controllers with
//! viewport collision flipping, 500 ms keyboard typeahead, and focus restoration.

mod anchored;
mod context;

use surface_app::View;
use surface_material::{
    CommandMenuEntry, CommandMenuItem, CommandMenuMeasurement, CommandMenuOptions, MaterialSymbol,
    MenuAtOptions, SharedMenuTypeahead, Theme, VectorIcon,
};
use weave_desktop::{Action, action};

pub use anchored::MenuController;
pub use context::{ContextMenuOpen, ContextMenuState};

/// Alias for a `surface-material` command menu entry bound to [`Action`].
pub type MenuEntry<'a> = CommandMenuEntry<'a, Action>;

/// Alias for a `surface-material` command menu item bound to [`Action`].
pub type MenuItem<'a> = CommandMenuItem<'a, Action>;

/// Alias for [`MenuController`], matching ADR 0014 naming.
pub type MenuState = MenuController;

/// Ergonomic builder for a desktop menu item with icons, checkmarks, and
/// disabled states.
pub struct DesktopMenuItem<'a> {
    id: &'a str,
    label: &'a str,
    leading_icon: Option<VectorIcon>,
    trailing_icon: Option<VectorIcon>,
    checked: bool,
    disabled: bool,
    on_press: Action,
}

impl<'a> DesktopMenuItem<'a> {
    /// Start an enabled menu item with caller-controlled stable `id`.
    pub fn new(id: &'a str, label: &'a str, on_press: Action) -> Self {
        Self {
            id,
            label,
            leading_icon: None,
            trailing_icon: None,
            checked: false,
            disabled: false,
            on_press,
        }
    }

    /// Attach a leading [`MaterialSymbol`] icon.
    pub fn leading_symbol(mut self, symbol: MaterialSymbol) -> Self {
        self.leading_icon = Some(symbol.icon().clone());
        self
    }

    /// Attach a trailing [`MaterialSymbol`] icon.
    pub fn trailing_symbol(mut self, symbol: MaterialSymbol) -> Self {
        self.trailing_icon = Some(symbol.icon().clone());
        self
    }

    /// Attach a custom leading [`VectorIcon`].
    pub fn leading_icon(mut self, icon: VectorIcon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Attach a custom trailing [`VectorIcon`].
    pub fn trailing_icon(mut self, icon: VectorIcon) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    /// Toggle an active checkmark (`MaterialSymbol::Check`) without overwriting
    /// an explicit trailing icon.
    ///
    /// When `checked` is `true`, the checkmark occupies the trailing slot if it
    /// is free, otherwise the leading slot if it is free; setting `checked(false)`
    /// cleanly clears the checkmark state.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Disable this menu item (skipped by roving arrows and typeahead).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Convert into a [`MenuEntry`] ready for [`context_menu`] or [`anchored_menu`].
    pub fn into_entry(self) -> MenuEntry<'a> {
        let mut leading_icon = self.leading_icon;
        let mut trailing_icon = self.trailing_icon;
        if self.checked {
            if trailing_icon.is_none() {
                trailing_icon = Some(MaterialSymbol::Check.icon().clone());
            } else if leading_icon.is_none() {
                leading_icon = Some(MaterialSymbol::Check.icon().clone());
            }
        }
        CommandMenuEntry::Item(CommandMenuItem {
            id: self.id,
            label: self.label,
            leading_icon,
            trailing_icon,
            disabled: self.disabled,
            on_press: self.on_press,
        })
    }
}

impl<'a> From<DesktopMenuItem<'a>> for MenuEntry<'a> {
    fn from(item: DesktopMenuItem<'a>) -> Self {
        item.into_entry()
    }
}

/// Shorthand for a plain enabled [`MenuEntry`] without icons.
pub fn menu_item<'a>(id: &'a str, label: &'a str, on_press: Action) -> MenuEntry<'a> {
    DesktopMenuItem::new(id, label, on_press).into_entry()
}

/// Semantic horizontal separator between menu item groups.
pub fn menu_separator(id: &str) -> MenuEntry<'_> {
    CommandMenuEntry::Separator { id }
}

/// Build a point-anchored context menu with focus-only live 500 ms typeahead
/// (zero unnecessary view rebuilds), automatic viewport edge collision flipping,
/// roving keyboard navigation, `Escape` / outside-click dismissal, and focus
/// restoration.
pub fn context_menu<'a>(
    theme: &Theme,
    options: MenuAtOptions<'_>,
    entries: impl IntoIterator<Item = MenuEntry<'a>>,
    on_dismiss: Action,
) -> View<Action> {
    theme.command_menu_at(options, entries, on_dismiss)
}

/// Like [`context_menu`], notifying `on_typeahead_focus` whenever keyboard
/// typeahead moves focus to a matching item ID.
pub fn context_menu_with_typeahead<'a>(
    theme: &Theme,
    options: MenuAtOptions<'_>,
    entries: impl IntoIterator<Item = MenuEntry<'a>>,
    on_typeahead_focus: impl Fn(&str) -> Action + 'static,
    on_dismiss: Action,
) -> View<Action> {
    theme.command_menu_at_with_typeahead(options, entries, on_typeahead_focus, on_dismiss)
}

/// Like [`context_menu_with_typeahead`], backed by a caller-owned
/// [`SharedMenuTypeahead`] buffer so multi-character prefixes survive every
/// view rebuild.
pub fn context_menu_with_typeahead_state<'a>(
    theme: &Theme,
    options: MenuAtOptions<'_>,
    entries: impl IntoIterator<Item = MenuEntry<'a>>,
    state: &SharedMenuTypeahead,
    on_typeahead_focus: impl Fn(&str) -> Action + 'static,
    on_dismiss: Action,
) -> View<Action> {
    theme.command_menu_at_with_typeahead_state(
        options,
        entries,
        state,
        on_typeahead_focus,
        on_dismiss,
    )
}

/// Build a point-anchored menu containing caller-authored custom [`View`] rows
/// (such as a composite sort header + scrollable list + footer) with automatic
/// viewport edge flipping, density scaling, and focus restoration.
pub fn context_menu_custom(
    theme: &Theme,
    options: MenuAtOptions<'_>,
    items: impl IntoIterator<Item = View<Action>>,
    on_dismiss: Action,
) -> View<Action> {
    theme.menu_at_with_options(options, items, on_dismiss)
}

/// Build a trigger-anchored command menu backed by [`CommandMenuMeasurement`]
/// with built-in 500 ms keyboard typeahead, roving navigation, and `Escape`
/// focus restoration.
pub fn anchored_menu<'a>(
    theme: &Theme,
    options: CommandMenuOptions<'_>,
    trigger: View<Action>,
    entries: impl IntoIterator<Item = MenuEntry<'a>>,
    on_dismiss: Action,
    measurement: &CommandMenuMeasurement,
) -> View<Action> {
    theme.command_menu_with_typeahead(
        options,
        trigger,
        entries,
        |_| action(|| {}),
        on_dismiss,
        measurement,
    )
}

/// Like [`anchored_menu`], backed by a caller-owned [`SharedMenuTypeahead`]
/// buffer so multi-character prefixes survive every view rebuild.
#[allow(clippy::too_many_arguments)]
pub fn anchored_menu_with_typeahead_state<'a>(
    theme: &Theme,
    options: CommandMenuOptions<'_>,
    trigger: View<Action>,
    entries: impl IntoIterator<Item = MenuEntry<'a>>,
    state: &SharedMenuTypeahead,
    on_typeahead_focus: impl Fn(&str) -> Action + 'static,
    on_dismiss: Action,
    measurement: &CommandMenuMeasurement,
) -> View<Action> {
    theme.command_menu_with_typeahead_state(
        options,
        trigger,
        entries,
        state,
        on_typeahead_focus,
        on_dismiss,
        measurement,
    )
}
