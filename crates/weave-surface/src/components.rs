//! Ergonomic [`WeaveHost`]-specialized component builders for all 40 Material 3
//! HTML component families.
//!
//! Every builder returns `Option<View>` (or `View` for [`icon`]), which
//! implements [`weave_view::IntoView`] and can be interpolated directly into
//! `weave::view!` without specifying `::<WeaveHost>` or calling [`crate::to_view`].

mod actions;
mod containment;
mod feedback;
mod inputs;
mod navigation;
mod pickers;

pub use actions::{
    baseline_button, button, button_group, extended_fab, fab, fab_menu, icon, icon_button,
    segmented_button, split_button,
};
pub use containment::{
    bottom_sheet, card, carousel, dialog, divider, list, menu, side_sheet, tooltip,
};
pub use feedback::{
    badge, banner, circular_progress, linear_progress, loading_indicator, progress_indicator,
    snackbar, table,
};
pub use inputs::{
    checkbox, chip, chip_group, radio, radio_group, scroll_field, search, select, slider, switch,
    text_field,
};
pub use navigation::{app_scaffold, nav_bar, nav_drawer, nav_rail, tabs, toolbar, top_app_bar};
pub use pickers::{date_picker, date_range_picker, docked_date_picker, time_picker};
