//! Material 3 HTML components from Surface inside Weave views.
//!
//! - [`WeaveHost`] connects `surface-material-html` trees to [`weave_view::View`]
//!   slots and browser event handlers.
//! - [`to_view`] converts a `Node<WeaveHost>` into a [`weave_view::View`] without
//!   double escaping.
//! - With the `ssr` feature, [`assets_router`] serves the hashed Surface CSS and
//!   Light-DOM Custom Elements JS assets under `/_surface/`.
//! - [`SurfaceStyles`], [`SurfaceScripts`], [`css_href`], [`elements_js_href`],
//!   and [`theme_style`] wire stylesheets, scripts, and custom seed themes into
//!   a page head while respecting Weave's `base_path` and CSP.

mod assets;
mod components;
mod convert;
mod host;

#[cfg(feature = "ssr")]
pub use assets::assets_router;
pub use assets::{
    SurfaceScripts, SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, css_href,
    elements_js_href, surface_scripts, surface_styles, theme_style,
};
pub use components::{
    app_scaffold, badge, banner, baseline_button, button, card, checkbox, chip, chip_group, dialog,
    icon, menu, nav_drawer, nav_rail, radio, radio_group, select, snackbar, switch, table, tabs,
    text_field, top_app_bar,
};
pub use convert::{event_name, to_view, to_views};
pub use host::{WeaveHandler, WeaveHost, on_event};
pub use surface_material_html as html;
pub use surface_material_html::{
    AppScaffoldOptions, BadgeKind, BadgeOptions, BannerOptions, BannerSeverity,
    BaselineButtonOptions, ButtonAction, ButtonAppearance, ButtonIcon, ButtonOptions, ButtonShape,
    ButtonSize, COMBINED_CSS_HASH, CardAction, CardButtonAction, CardContent, CardKind,
    CardOptions, CardTag, CheckboxOptions, CheckboxState, ChipAction, ChipGroupOptions, ChipKind,
    ChipOptions, ChipRemoveAction, DialogOptions, ELEMENTS_JS_HASH, Href, IconSource, MenuEntry,
    MenuItem, MenuItemAction, MenuOptions, MenuPlacement, NavDestination, NavDrawerKind,
    NavDrawerOptions, NavDrawerSection, NavRailOptions, RadioGroupOptions, RadioOption,
    RadioOptions, RadioOrientation, SelectAppearance, SelectItem, SelectOption, SelectOptions,
    SnackbarOptions, SubmitAction, SwitchOptions, TabItem, TableAlign, TableColumn, TableDensity,
    TableOptions, TableRow, TableSort, TabsAppearance, TabsOptions, TextFieldAdornments,
    TextFieldAffix, TextFieldAppearance, TextFieldCounterOptions, TextFieldEditability,
    TextFieldKind, TextFieldLines, TextFieldOptions, TopAppBarAppearance, TopAppBarOptions,
    VERSION,
};
pub use surface_material_tokens as tokens;
pub use surface_material_tokens::{ColorScheme, ContrastLevel, DEFAULT_SEED, MaterialSymbol, Rgba};
