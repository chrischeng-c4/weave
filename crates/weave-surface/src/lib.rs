//! Material 3 components from Surface inside Weave views.
//!
//! The default `html` feature renders Light DOM. Enable `ssr` to serve the web
//! assets. For native controls alone, disable default features and enable
//! `desktop`. All configurations re-export the shared design tokens, including
//! [`Density`], [`TargetMode`], [`MotionScheme`], [`ColorScheme`] and [`MaterialSymbol`].
#![cfg_attr(
    feature = "html",
    doc = "
# HTML components

[`WeaveHost`] connects `surface-material-html` trees to [`weave_view::View`]
slots and browser event handlers.
[`to_view`] converts a `Node<WeaveHost>` into a [`weave_view::View`] without
double escaping.

[`live`] gives a signal or a closure to a `live_…` option of a component, which
then changes in place in an island. [`live_tabs`] does it for tabs.

[`SurfaceStyles`], [`SurfaceScripts`], [`css_href`], [`elements_js_href`]
and [`theme_style`] add stylesheets, scripts and custom seed themes to the
page head while respecting Weave's `base_path` and CSP."
)]
#![cfg_attr(
    feature = "ssr",
    doc = "
# Server assets

[`assets_router`] serves the hashed Surface CSS and custom element scripts
under `/_surface/`."
)]
#![cfg_attr(
    feature = "desktop",
    doc = "
# Desktop controls

[`desktop`] provides reactive Material 3 themes, `View<weave_desktop::Action>`
builders and controllers backed by `surface-material` and `weave-desktop`."
)]

#[cfg(feature = "html")]
mod assets;
#[cfg(all(feature = "html", target_arch = "wasm32"))]
mod bind;
#[cfg(feature = "html")]
mod components;
#[cfg(feature = "html")]
mod convert;
#[cfg(feature = "desktop")]
pub mod desktop;
#[cfg(feature = "html")]
mod host;
#[cfg(feature = "html")]
mod live;
#[cfg(feature = "html")]
mod tabs;

#[cfg(feature = "ssr")]
pub use assets::assets_router;
#[cfg(feature = "html")]
pub use assets::{
    SurfaceScripts, SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, css_href,
    elements_js_href, surface_scripts, surface_styles, theme_style,
};
#[cfg(feature = "html")]
pub use components::{
    app_scaffold, badge, banner, baseline_button, bottom_sheet, button, button_group, card,
    carousel, checkbox, chip, chip_group, circular_progress, date_picker, date_range_picker,
    dialog, divider, docked_date_picker, extended_fab, fab, fab_menu, icon, icon_button,
    linear_progress, list, loading_indicator, menu, nav_bar, nav_drawer, nav_rail,
    progress_indicator, radio, radio_group, scroll_field, search, segmented_button, select,
    side_sheet, slider, snackbar, split_button, switch, table, tabs, text_field, time_picker,
    toolbar, tooltip, top_app_bar,
};
#[cfg(feature = "html")]
pub use convert::{event_name, to_view, to_views};
#[cfg(feature = "html")]
pub use host::{WeaveHandler, WeaveHost, on_event};
#[cfg(feature = "html")]
pub use live::{IntoLive, live};
#[cfg(feature = "html")]
pub use surface_material_html as html;
#[cfg(feature = "html")]
pub use surface_material_html::{
    AppScaffoldOptions, BadgeKind, BadgeOptions, BannerOptions, BannerSeverity,
    BaselineButtonOptions, BottomSheetOptions, ButtonAction, ButtonAppearance, ButtonGroupItem,
    ButtonGroupKind, ButtonGroupOptions, ButtonGroupSelection, ButtonIcon, ButtonOptions,
    ButtonShape, ButtonSize, COMBINED_CSS_HASH, COMBINED_MIN_CSS_HASH, CalendarDate, CardAction,
    CardButtonAction, CardContent, CardKind, CardOptions, CardTag, CarouselItem, CarouselLayout,
    CarouselOptions, CheckboxOptions, CheckboxState, ChipAction, ChipGroupOptions, ChipKind,
    ChipOptions, ChipRemoveAction, DENSITY_ATTR, DatePickerOptions, DateRangePickerOptions,
    DialogOptions, DividerInset, DividerOptions, DividerOrientation, DividerWeight,
    DockedDatePickerOptions, ELEMENTS_JS_HASH, ELEMENTS_MIN_JS_HASH, ExtendedFabOptions,
    FabMenuItem, FabMenuOptions, FabOptions, FabPalette, FabSize, Href, IconButtonAppearance,
    IconButtonOptions, IconButtonShape, IconButtonSize, IconButtonWidth, IconSource, ListItem,
    ListItemAction, ListOptions, ListSelection, ListStyle, LoadingIndicatorKind,
    LoadingIndicatorOptions, MOTION_ATTR, MenuEntry, MenuItem, MenuItemAction, MenuOptions,
    MenuPlacement, NavBarLayout, NavBarOptions, NavDestination, NavDrawerKind, NavDrawerOptions,
    NavDrawerSection, NavRailOptions, ProgressIndicatorOptions, ProgressKind, ProgressShape,
    RadioGroupOptions, RadioOption, RadioOptions, RadioOrientation, ScrollChoice, ScrollFieldKind,
    ScrollFieldOptions, ScrollFieldSize, SearchKind, SearchOptions, SearchSuggestion,
    SearchSuggestionAction, SegmentAction, SegmentItem, SegmentedButtonOptions, SegmentedSelection,
    SelectAppearance, SelectItem, SelectOption, SelectOptions, SheetKind, SideSheetEdge,
    SideSheetOptions, SliderOptions, SliderSize, SnackbarOptions, SplitButtonAppearance,
    SplitButtonOptions, SubmitAction, SwitchOptions, TARGET_ATTR, TabItem, TableAlign, TableColumn,
    TableDensity, TableOptions, TableRow, TableSort, TabsAppearance, TabsOptions,
    TextFieldAdornments, TextFieldAffix, TextFieldAppearance, TextFieldCounterOptions,
    TextFieldEditability, TextFieldKind, TextFieldLines, TextFieldOptions, TimeClockFormat,
    TimePickerMode, TimePickerOptions, ToolbarKind, ToolbarOptions, ToolbarOrientation,
    ToolbarPalette, TooltipKind, TooltipOptions, TooltipPlacement, TopAppBarAppearance,
    TopAppBarOptions, VERSION, days_in_month,
};

#[cfg(feature = "html")]
pub use tabs::{live_tabs, selected_tab};

pub use surface_material_tokens as tokens;
pub use surface_material_tokens::{
    ColorScheme, ContrastLevel, DEFAULT_SEED, Density, MaterialSymbol, MotionScheme, Rgba,
    TargetMode,
};
