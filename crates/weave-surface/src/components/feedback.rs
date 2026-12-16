//! Communication, progress, and data component builders (`WeaveHost`-specialized):
//! badges, banners, snackbars, progress indicators, loading indicators, and tables.

use surface_material_html::{
    BadgeOptions, BannerOptions, LoadingIndicatorOptions, ProgressIndicatorOptions,
    SnackbarOptions, TableOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders a Material 3 dot or label badge.
pub fn badge(options: BadgeOptions<'_>) -> Option<View> {
    surface_material_html::badge::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 status or alert banner.
pub fn banner(options: BannerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::banner(options).map(to_view)
}

/// Renders a Material 3 snackbar (`<surface-snackbar>`).
pub fn snackbar(options: SnackbarOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::snackbar(options).map(to_view)
}

/// Renders a Material 3 linear or circular progress indicator.
pub fn progress_indicator(options: ProgressIndicatorOptions<'_>) -> Option<View> {
    surface_material_html::progress_indicator::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 linear progress indicator.
pub fn linear_progress(options: ProgressIndicatorOptions<'_>) -> Option<View> {
    surface_material_html::linear_progress::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 circular progress indicator.
pub fn circular_progress(options: ProgressIndicatorOptions<'_>) -> Option<View> {
    surface_material_html::circular_progress::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 expressive loading indicator.
pub fn loading_indicator(options: LoadingIndicatorOptions<'_>) -> Option<View> {
    surface_material_html::loading_indicator::<WeaveHost>(options).map(to_view)
}

/// Renders a Material 3 data table (`<surface-table>`).
pub fn table(options: TableOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::table(options).map(to_view)
}
