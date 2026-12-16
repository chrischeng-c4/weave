//! Selection, input, and search component builders (`WeaveHost`-specialized).

use surface_material_html::{
    CheckboxOptions, ChipGroupOptions, ChipOptions, RadioGroupOptions, RadioOptions,
    ScrollFieldOptions, SearchOptions, SelectOptions, SliderOptions, SwitchOptions,
    TextFieldOptions,
};
use weave_view::View;

use crate::convert::to_view;
use crate::host::WeaveHost;

/// Renders a Material 3 Outlined or Filled text field (`<surface-text-field>`).
pub fn text_field(options: TextFieldOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::text_field(options).map(to_view)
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

/// Renders a Material 3 continuous or discrete slider (`<surface-slider>`).
pub fn slider(options: SliderOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::slider(options).map(to_view)
}

/// Renders a Material 3 assist, filter, input, or suggestion chip.
pub fn chip(options: ChipOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::chip(options).map(to_view)
}

/// Renders a group of Material 3 chips.
pub fn chip_group(options: ChipGroupOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::chip_group(options).map(to_view)
}

/// Renders a Material 3 numeric or choices scroll field (`<surface-scroll-field>`).
pub fn scroll_field(options: ScrollFieldOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::scroll_field(options).map(to_view)
}

/// Renders a Material 3 Search Bar or Search View combobox (`<surface-search>`).
pub fn search(options: SearchOptions<'_, WeaveHost>) -> Option<View> {
    surface_material_html::search(options).map(to_view)
}
