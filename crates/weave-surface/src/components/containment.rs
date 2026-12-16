//! Containment and overlay component builders (`WeaveHost`-specialized): cards,
//! dialogs, menus, sheets, carousels, dividers, lists, and tooltips.

use surface_material_html::{
    BottomSheetOptions, CardContent, CardOptions, CarouselOptions, DialogOptions, DividerOptions,
    ListOptions, MenuOptions, SideSheetOptions, TooltipOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders a Material 3 Elevated, Filled, or Outlined card (`<surface-card>`).
pub fn card(
    options: CardOptions<'_, WeaveHost>,
    content: CardContent<'_, WeaveHost>,
) -> Option<View> {
    surface_material_html::card(options, content).map(to_view)
}

/// Renders a Material 3 modal dialog (`<surface-dialog>`).
pub fn dialog(options: DialogOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::dialog(options).map(to_view)
}

/// Renders a Material 3 anchored menu (`<surface-menu>`).
pub fn menu(options: MenuOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::menu(options).map(to_view)
}

/// Renders a Material 3 modal or standard bottom sheet (`<surface-sheet>`).
pub fn bottom_sheet(options: BottomSheetOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::bottom_sheet(options).map(to_view)
}

/// Renders a Material 3 modal or standard side sheet (`<surface-sheet>`).
pub fn side_sheet(options: SideSheetOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::side_sheet(options).map(to_view)
}

/// Renders a Material 3 hero or multi-browse carousel (`<surface-carousel>`).
pub fn carousel(options: CarouselOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::carousel(options).map(to_view)
}

/// Renders a Material 3 horizontal or vertical divider.
pub fn divider(options: DividerOptions<'_>) -> Option<View> {
    surface_material_html::divider::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 standard or expressive list (`<surface-list>`).
pub fn list(options: ListOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::list(options).map(to_view)
}

/// Renders a Material 3 plain or rich tooltip (`<surface-tooltip>`).
pub fn tooltip(options: TooltipOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::tooltip(options).map(to_view)
}
