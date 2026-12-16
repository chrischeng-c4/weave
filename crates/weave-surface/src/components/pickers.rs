//! Date and time picker component builders (`WeaveHost`-specialized).

use surface_material_html::{
    DatePickerOptions, DateRangePickerOptions, DockedDatePickerOptions, TimePickerOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders a Material 3 modal date picker (`<surface-date-picker>`).
pub fn date_picker(options: DatePickerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::date_picker(options).map(to_view)
}

/// Renders a Material 3 docked date picker (`<surface-date-picker>`).
pub fn docked_date_picker(options: DockedDatePickerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::docked_date_picker(options).map(to_view)
}

/// Renders a Material 3 date range picker (`<surface-date-picker>`).
pub fn date_range_picker(options: DateRangePickerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::date_range_picker(options).map(to_view)
}

/// Renders a Material 3 dial, input, or scroll time picker (`<surface-time-picker>`).
pub fn time_picker(options: TimePickerOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::time_picker(options).map(to_view)
}
