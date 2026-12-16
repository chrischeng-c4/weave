//! Navigation and bar component builders (`WeaveHost`-specialized): top app bar,
//! nav bar, nav rail, nav drawer, tabs, toolbar, and responsive app scaffold.

use surface_material_html::{
    AppScaffoldOptions, NavBarOptions, NavDrawerOptions, NavRailOptions, TabsOptions,
    ToolbarOptions, TopAppBarOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders a Material 3 top app bar (`<header class="sm-app-bar">`).
pub fn top_app_bar(options: TopAppBarOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::top_app_bar(options).map(to_view)
}

/// Renders a Material 3 bottom navigation bar (`<nav class="sm-nav-bar">`).
pub fn nav_bar(options: NavBarOptions<'_>) -> Option<View> {
    surface_material_html::nav_bar::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 navigation rail (`<nav class="sm-nav-rail">`).
pub fn nav_rail(options: NavRailOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::nav_rail(options).map(to_view)
}

/// Renders a Material 3 standard or modal navigation drawer (`<surface-drawer>`).
pub fn nav_drawer(options: NavDrawerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::nav_drawer(options).map(to_view)
}

/// Renders Material 3 Primary or Secondary tabs (`<surface-tabs>`).
pub fn tabs(options: TabsOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::tabs(options).map(to_view)
}

/// Renders a Material 3 docked or floating toolbar (`<surface-toolbar>`).
pub fn toolbar(options: ToolbarOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::toolbar(options).map(to_view)
}

/// Renders a Material 3 responsive application scaffold with skip link, top bar,
/// navigation region, and `<main>`.
pub fn app_scaffold(options: AppScaffoldOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::app_scaffold(options).map(to_view)
}
