//! Ergonomic [`WeaveHost`]-specialized component builders for all 11 Material 3
//! HTML component families.
//!
//! Every builder returns `Option<View>` (or `View` for [`icon`]), which
//! implements [`weave_view::IntoView`] and can be interpolated directly into
//! `weave::view!` without specifying `::<WeaveHost>` or calling [`crate::to_view`].

use surface_material_html::{
    AppScaffoldOptions, BadgeOptions, BannerOptions, BaselineButtonOptions, ButtonOptions,
    CardContent, CardOptions, CheckboxOptions, ChipGroupOptions, ChipOptions, DialogOptions,
    IconSource, MenuOptions, NavDrawerOptions, NavRailOptions, RadioGroupOptions, RadioOptions,
    SelectOptions, SnackbarOptions, SwitchOptions, TableOptions, TabsOptions, TextFieldOptions,
    TopAppBarOptions,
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

/// Renders a Material 3 Outlined or Filled text field (`<surface-text-field>`).
pub fn text_field(options: TextFieldOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::text_field(options).map(to_view)
}

/// Renders a Material 3 Elevated, Filled, or Outlined card (`<surface-card>`).
pub fn card(
    options: CardOptions<'_, WeaveHost>,
    content: CardContent<'_, WeaveHost>,
) -> Option<View> {
    surface_material_html::card(options, content).map(to_view)
}

/// Renders a Material 3 checkbox (`<surface-checkbox>`).
pub fn checkbox(options: CheckboxOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::checkbox(options).map(to_view)
}

/// Renders a Material 3 switch (`<surface-switch>`).
pub fn switch(options: SwitchOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::switch(options).map(to_view)
}

/// Renders a standalone Material 3 radio button (`<surface-radio>`).
pub fn radio(options: RadioOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::radio(options).map(to_view)
}

/// Renders a Material 3 radio group (`<fieldset>` + `<legend>`).
pub fn radio_group(options: RadioGroupOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::radio_group(options).map(to_view)
}

/// Renders a Material 3 Outlined or Filled select (`<surface-select>`).
pub fn select(options: SelectOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::select(options).map(to_view)
}

/// Renders a Material 3 modal dialog (`<surface-dialog>`).
pub fn dialog(options: DialogOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::dialog(options).map(to_view)
}

/// Renders a Material 3 menu (`<surface-menu>`).
pub fn menu(options: MenuOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::menu(options).map(to_view)
}

/// Renders Material 3 Primary or Secondary tabs (`<surface-tabs>`).
pub fn tabs(options: TabsOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::tabs(options).map(to_view)
}

/// Renders a Material 3 data table (`<surface-table>`).
pub fn table(options: TableOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::table(options).map(to_view)
}

/// Renders a Material 3 top app bar (`<header class="sm-app-bar">`).
pub fn top_app_bar(options: TopAppBarOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::top_app_bar(options).map(to_view)
}

/// Renders a Material 3 navigation rail (`<nav class="sm-nav-rail">`).
pub fn nav_rail(options: NavRailOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::nav_rail(options).map(to_view)
}

/// Renders a Material 3 standard or modal navigation drawer (`<surface-drawer>`).
pub fn nav_drawer(options: NavDrawerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::nav_drawer(options).map(to_view)
}

/// Renders a Material 3 responsive application scaffold with skip link, top bar,
/// navigation region, and `<main>`.
pub fn app_scaffold(options: AppScaffoldOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::app_scaffold(options).map(to_view)
}

/// Renders a Material 3 assist, filter, input, or suggestion chip.
pub fn chip(options: ChipOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::chip(options).map(to_view)
}

/// Renders a group of Material 3 chips.
pub fn chip_group(options: ChipGroupOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::chip_group(options).map(to_view)
}

/// Renders a Material 3 dot or label badge.
pub fn badge(options: BadgeOptions<'_>) -> Option<View> {
    surface_material_html::badge::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 snackbar (`<surface-snackbar>`).
pub fn snackbar(options: SnackbarOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::snackbar(options).map(to_view)
}

/// Renders a Material 3 status or alert banner.
pub fn banner(options: BannerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::banner(options).map(to_view)
}
