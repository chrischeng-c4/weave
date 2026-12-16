//! Ergonomic Material 3 desktop segmented controls (`2..=5` choices) bound to
//! [`weave_desktop::Action`].

use surface_app::View;
use surface_material::{
    BaselineSegmentedButtonOptions, BaselineSegmentedItem, BaselineSegmentedSelection,
    BaselineSegmentedStyle, Density, Theme, VectorIcon, shape::LayoutDirection,
};
use weave_desktop::{Action, action};
use weave_reactive::WriteSignal;

const DEFAULT_SEGMENT_WIDTH: f32 = 104.;
const MIN_DEFAULT_WIDTH: f32 = 160.;
const MAX_DEFAULT_WIDTH: f32 = 440.;

/// One selectable option in a [`SegmentedControl`] or [`segmented_control`].
///
/// The caller controls the exact `id`, which is preserved verbatim as the
/// underlying `Role::Radio` or `Role::Checkbox` node's stable ID.
pub struct SegmentedChoice<'a> {
    pub id: &'a str,
    pub label: Option<&'a str>,
    pub name: Option<&'a str>,
    pub icon: Option<&'a VectorIcon>,
    pub disabled: bool,
    pub on_select: Action,
}

impl<'a> SegmentedChoice<'a> {
    /// Create a labeled segment choice with a caller-owned stable `id`.
    pub fn new(id: &'a str, label: &'a str, on_select: Action) -> Self {
        Self {
            id,
            label: Some(label),
            name: None,
            icon: None,
            disabled: false,
            on_select,
        }
    }

    /// Create a labeled segment choice that writes `value` into a reactive
    /// [`WriteSignal`] when activated.
    pub fn set_signal<T: Clone + 'static>(
        id: &'a str,
        label: &'a str,
        setter: WriteSignal<T>,
        value: T,
    ) -> Self {
        Self::new(id, label, action(move || setter.set(value.clone())))
    }

    /// Create an icon-only segment choice with an explicit accessible `name`.
    pub fn icon_only(id: &'a str, name: &'a str, icon: &'a VectorIcon, on_select: Action) -> Self {
        Self {
            id,
            label: None,
            name: Some(name),
            icon: Some(icon),
            disabled: false,
            on_select,
        }
    }

    /// Attach a leading [`VectorIcon`] (hidden when the active checkmark shows
    /// on a labeled segment, matching Material 3 specs).
    pub fn with_icon(mut self, icon: &'a VectorIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Override the accessible name exposed to assistive technologies.
    pub fn with_name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// Mark this choice as disabled.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn into_material(self) -> BaselineSegmentedItem<'a, Action> {
        BaselineSegmentedItem {
            id: self.id,
            label: self.label,
            name: self.name,
            icon: self.icon,
            disabled: self.disabled,
            on_activate: self.on_select,
        }
    }
}

/// Fluent builder wrapping [`Theme::baseline_segmented_button_styled`] for 2–5
/// equal-width desktop segments at the theme's [`Density`] (`32 dp` at
/// [`Density::Compact`]), with roving keyboard navigation, configurable active
/// checkmark (`show_selected_icon`, default `true`), single-line labels
/// (`single_line_labels`, default `true`), keyboard-only `3 px` focus ring +
/// `2 px` offset, and Expressive pressed corner morphing.
pub struct SegmentedControl<'a> {
    id: &'a str,
    name: &'a str,
    available_width: Option<f32>,
    direction: LayoutDirection,
    text_scale: f32,
    density: Option<Density>,
    show_selected_icon: bool,
    single_line_labels: bool,
    choices: Vec<SegmentedChoice<'a>>,
}

impl<'a> SegmentedControl<'a> {
    /// Start a segmented control group with stable container `id` and
    /// accessible `name`.
    pub fn new(id: &'a str, name: &'a str) -> Self {
        Self {
            id,
            name,
            available_width: None,
            direction: LayoutDirection::LeftToRight,
            text_scale: 1.0,
            density: None,
            show_selected_icon: true,
            single_line_labels: true,
            choices: Vec::new(),
        }
    }

    /// Set the available width (logical dp) allocated to the control.
    ///
    /// Equal-width segments split `(available_width - 10)` across all choices,
    /// so allocate at least `n * (widest_label + check_slot + 2 * inset) + 10`
    /// (`check_slot = 26 dp` when `show_selected_icon` is enabled) so labels
    /// fit comfortably without clipping or wrapping.
    pub fn width(mut self, available_width: f32) -> Self {
        self.available_width = Some(available_width);
        self
    }

    /// Set horizontal layout direction (`LeftToRight` or `RightToLeft`).
    pub fn direction(mut self, direction: LayoutDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Set the label text scale factor (default `1.0`).
    pub fn text_scale(mut self, text_scale: f32) -> Self {
        self.text_scale = text_scale;
        self
    }

    /// Override the theme's [`Density`] for this control alone.
    pub fn density(mut self, density: Density) -> Self {
        self.density = Some(density);
        self
    }

    /// Show or hide the 18 dp active checkmark on selected labeled segments
    /// (M3 `showSelectedIcon`, default `true`). Disable for tight 4–5 segment
    /// dense toolbars where selection is communicated by container fill alone.
    pub fn show_selected_icon(mut self, show: bool) -> Self {
        self.show_selected_icon = show;
        self
    }

    /// Keep every segment label on a single line so faces hold their density
    /// height instead of expanding vertically (default `true`).
    pub fn single_line_labels(mut self, single_line: bool) -> Self {
        self.single_line_labels = single_line;
        self
    }

    /// Append one [`SegmentedChoice`].
    pub fn choice(mut self, choice: SegmentedChoice<'a>) -> Self {
        self.choices.push(choice);
        self
    }

    /// Append multiple [`SegmentedChoice`] items.
    pub fn choices(mut self, choices: impl IntoIterator<Item = SegmentedChoice<'a>>) -> Self {
        self.choices.extend(choices);
        self
    }

    /// Build a single-select (`Role::RadioGroup`) segmented control where
    /// `selected_id` matches the active choice's ID.
    pub fn single(self, theme: &Theme, selected_id: &str) -> Option<View<Action>> {
        self.build(theme, BaselineSegmentedSelection::Single(selected_id))
    }

    /// Build a multi-select (`Role::Group`) segmented control where
    /// `selected_ids` contains the active choice IDs.
    pub fn multi(self, theme: &Theme, selected_ids: &[&str]) -> Option<View<Action>> {
        self.build(theme, BaselineSegmentedSelection::Multiple(selected_ids))
    }

    fn build(
        self,
        theme: &Theme,
        selection: BaselineSegmentedSelection<'_>,
    ) -> Option<View<Action>> {
        let themed = theme.with_density_override(self.density);
        let available_width = self.available_width.unwrap_or_else(|| {
            (self.choices.len() as f32 * DEFAULT_SEGMENT_WIDTH)
                .clamp(MIN_DEFAULT_WIDTH, MAX_DEFAULT_WIDTH)
        });
        let options = BaselineSegmentedButtonOptions {
            id: self.id,
            name: self.name,
            available_width,
            direction: self.direction,
            text_scale: self.text_scale,
            selection,
        };
        let style = BaselineSegmentedStyle::default()
            .with_selected_icon(self.show_selected_icon)
            .with_single_line_labels(self.single_line_labels);
        themed.baseline_segmented_button_styled(
            options,
            self.choices.into_iter().map(SegmentedChoice::into_material),
            style,
        )
    }
}

/// Concise helper for a single-select Material 3 segmented control.
pub fn segmented_control<'a>(
    theme: &Theme,
    id: &'a str,
    name: &'a str,
    selected_id: &'a str,
    available_width: f32,
    choices: impl IntoIterator<Item = SegmentedChoice<'a>>,
) -> Option<View<Action>> {
    SegmentedControl::new(id, name)
        .width(available_width)
        .choices(choices)
        .single(theme, selected_id)
}

/// Concise helper for a multi-select Material 3 segmented control.
pub fn segmented_control_multi<'a>(
    theme: &Theme,
    id: &'a str,
    name: &'a str,
    selected_ids: &'a [&'a str],
    available_width: f32,
    choices: impl IntoIterator<Item = SegmentedChoice<'a>>,
) -> Option<View<Action>> {
    SegmentedControl::new(id, name)
        .width(available_width)
        .choices(choices)
        .multi(theme, selected_ids)
}
