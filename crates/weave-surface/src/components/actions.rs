//! Action component builders (`WeaveHost`-specialized): buttons, icon buttons,
//! segmented buttons, button groups, split buttons, FABs, and inline icons.

use surface_material_html::{
    BaselineButtonOptions, ButtonGroupOptions, ButtonOptions, ExtendedFabOptions, FabMenuOptions,
    FabOptions, IconButtonOptions, IconSource, SegmentedButtonOptions, SplitButtonOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders an inline decorative Material SVG icon.
pub fn icon(source: impl Into<IconSource>) -> View {
    to_view(surface_material_html::icon_node::<WeaveHost>(
        &source.into(),
        None,
    ))
}

/// Renders an Expressive Material 3 button (`<surface-button>`).
pub fn button(options: ButtonOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::button(options).map(to_view)
}

/// Renders a Baseline Material 3 button (`<surface-button>`).
pub fn baseline_button(options: BaselineButtonOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::baseline_button(options).map(to_view)
}

/// Renders a Material 3 icon button (`<surface-icon-button>`).
pub fn icon_button(options: IconButtonOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::icon_button(options).map(to_view)
}

/// Renders a Material 3 segmented button (`<surface-segmented-button>`).
pub fn segmented_button(options: SegmentedButtonOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::segmented_button(options).map(to_view)
}

/// Renders a Material 3 standard or connected button group (`<surface-button-group>`).
pub fn button_group(options: ButtonGroupOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::button_group(options).map(to_view)
}

/// Renders a Material 3 split button with trailing disclosure menu (`<surface-split-button>`).
pub fn split_button(options: SplitButtonOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::split_button(options).map(to_view)
}

/// Renders a Material 3 Floating Action Button (`.sm-fab`).
pub fn fab(options: FabOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::fab(options).map(to_view)
}

/// Renders a Material 3 Extended Floating Action Button (`.sm-fab--extended`).
pub fn extended_fab(options: ExtendedFabOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::extended_fab(options).map(to_view)
}

/// Renders a Material 3 expandable FAB speed-dial menu (`<surface-fab-menu>`).
pub fn fab_menu(options: FabMenuOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::fab_menu(options).map(to_view)
}
