//! Material Design 3 (M3 Expressive) desktop bridge for `weave-desktop` apps.
//!
//! Combines `surface-material` Canvas widgets with `weave-reactive` signals and
//! [`weave_desktop::Action`] callbacks without pulling any HTML or server
//! dependencies into native builds (`default-features = false, features = ["desktop"]`).

mod banner;
mod menu;
mod search;
mod segmented;
mod snackbar;
mod theme;
mod tooltip;

pub use surface_material as material;
pub use surface_material::motion::{MotionScheme, MotionSpeed, MotionSpring, MotionTrack};
pub use surface_material::shape::LayoutDirection;
pub use surface_material::{
    BannerAction, BannerOptions, BannerSeverity, BaselineSegmentedButtonOptions,
    BaselineSegmentedItem, BaselineSegmentedSelection, BaselineSegmentedStyle, ButtonAppearance,
    ButtonIcon, ButtonKind, ButtonOptions, ButtonShape, ButtonSize, CheckValue, ColorScheme,
    CommandMenuEntry, CommandMenuItem, CommandMenuMeasurement, CommandMenuOptions, DataTableAlign,
    DataTableColumn, DataTableOptions, DataTableRow, DataTableSort, Density, Elevation,
    MaterialSymbol, MenuAnchor, MenuAtOptions, MenuLayout, MenuPlacement, MenuTypeahead,
    MenuTypeaheadItem, SelectAppearance, SelectMeasurement, SelectOption, SelectOptions,
    SharedMenuTypeahead, SnackbarDuration, SnackbarId, SnackbarOptions,
    SnackbarQueue as RawSnackbarQueue, TYPEAHEAD_TIMEOUT_MS, TargetMode, Theme, TooltipInput,
    TooltipKind, TooltipOptions, TooltipPlacement, TooltipSide, TooltipState as RawTooltipState,
    TooltipUpdate, VectorIcon, place_menu, place_menu_at_point, place_tooltip,
};
pub use surface_material_tokens as tokens;

pub use banner::{BannerView, banner, banner_action};
pub use menu::{
    ContextMenuOpen, ContextMenuState, DesktopMenuItem, MenuController, MenuEntry, MenuItem,
    MenuState, anchored_menu, anchored_menu_with_typeahead_state, context_menu,
    context_menu_custom, context_menu_with_typeahead, context_menu_with_typeahead_state, menu_item,
    menu_separator,
};
pub use search::{SearchKeyOutcome, SearchState};
pub use segmented::{
    SegmentedChoice, SegmentedControl, segmented_control, segmented_control_multi,
};
pub use snackbar::{SnackbarQueue, SnackbarTicket};
pub use theme::{DesktopTheme, ReactiveDesktopTheme};
pub use tooltip::TooltipState;
