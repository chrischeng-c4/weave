//! `/console`: comprehensive Material 3 HTML showcase covering all 11 Surface
//! component families, Light-DOM Web Components (`<SurfaceScripts/>`), custom
//! seed theme (`theme_style`), Weave `base_path`, `#[server]` RPC, True
//! Hydration, `<Show>`, `<For>`, and cross-island `shared_signal`.

use weave::{Head, HeadProps, PageRequest, View, view};
use weave_surface::{
    AppScaffoldOptions, BadgeOptions, BannerOptions, BannerSeverity, BaselineButtonOptions,
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, CardContent, CardKind, CardOptions,
    CheckboxOptions, CheckboxState, ChipAction, ChipGroupOptions, ChipKind, ChipOptions,
    ChipRemoveAction, DialogOptions, Href, MaterialSymbol, MenuItem, MenuItemAction, MenuOptions,
    MenuPlacement, NavDestination, NavDrawerKind, NavDrawerOptions, NavDrawerSection,
    NavRailOptions, RadioGroupOptions, RadioOption, RadioOrientation, SelectAppearance,
    SelectOption, SelectOptions, SnackbarOptions, SubmitAction, SurfaceScripts,
    SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, SwitchOptions, TabItem, TableAlign,
    TableColumn, TableDensity, TableOptions, TableRow, TableSort, TabsAppearance, TabsOptions,
    TextFieldAppearance, TextFieldLines, TextFieldOptions, TopAppBarAppearance, TopAppBarOptions,
    WeaveHandler, app_scaffold, badge, banner, baseline_button, button, card, checkbox, chip,
    chip_group, dialog, menu, nav_drawer, nav_rail, radio_group, select, snackbar, switch, table,
    tabs, text_field, theme_style, top_app_bar,
};

use crate::islands::console_controls::{ConsoleControls, ConsoleControlsProps};
use crate::islands::console_summary::{ConsoleSummary, ConsoleSummaryProps};
use crate::store::ConsoleStore;

const CONSOLE_CSS: &str = r#"
@layer app-base, surface-material;
@layer app-base {
  *, *::before, *::after {
    box-sizing: border-box;
  }
  html, body {
    margin: 0;
    padding: 0;
    font-family: var(--md-ref-typeface-plain, system-ui, sans-serif);
    background-color: var(--md-sys-color-background, Canvas);
    color: var(--md-sys-color-on-background, CanvasText);
  }
  .console-stack {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    max-inline-size: 64rem;
  }
  .console-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(17rem, 1fr));
    gap: 1rem;
  }
  .console-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
  }
  .console-field-stack {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }
  .island-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }
  .island-toolbar,
  .island-rpc-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }
  .island-input {
    min-block-size: 2.5rem;
    padding: 0.375rem 0.75rem;
    border-radius: 0.25rem;
    border: 1px solid var(--md-sys-color-outline, CanvasText);
    background-color: var(--md-sys-color-surface, Canvas);
    color: var(--md-sys-color-on-surface, CanvasText);
  }
  .island-notes {
    margin: 0;
    padding-inline-start: 1.25rem;
  }
  .island-summary {
    margin-block-start: 0.5rem;
    padding: 0.5rem 0.75rem;
    border-radius: 0.5rem;
    background-color: var(--md-sys-color-surface-container-high, Canvas);
  }
  .island-muted {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant, GrayText);
  }
  .island-details {
    margin: 0;
    padding: 0.5rem 0.75rem;
    border-radius: 0.5rem;
    background-color: var(--md-sys-color-primary-container, Canvas);
    color: var(--md-sys-color-on-primary-container, CanvasText);
  }
}
"#;

pub async fn page(request: PageRequest) -> View {
    let base = request.base_path().to_owned();
    let notes = request
        .state::<ConsoleStore>()
        .map(ConsoleStore::notes)
        .unwrap_or_default();

    let feedback_href = Href::new(&request.href("/feedback")).expect("valid feedback href");
    let console_href = Href::new(&request.href("/console")).expect("valid console href");
    let root_href = Href::new(&request.href("/")).expect("valid root href");

    // 1. Navigation: Top App Bar + Rail + Modal Drawer + App Scaffold
    let drawer_toggle = button(
        ButtonOptions::new(
            "console-drawer-btn",
            "Menu",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(ButtonAppearance::Text)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Menu)
        .data("data-sm-drawer-toggle", "console-drawer"),
    )
    .unwrap();

    let open_dialog_btn = button(
        ButtonOptions::new(
            "open-deploy-dialog",
            "Deploy dialog",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(ButtonAppearance::Filled)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Bolt)
        .data("data-sm-dialog-open", "console-dialog"),
    )
    .unwrap();

    let bar = top_app_bar(
        TopAppBarOptions::new("console-bar", "Platform Console")
            .appearance(TopAppBarAppearance::Small)
            .elevated(true)
            .leading(drawer_toggle)
            .action(open_dialog_btn),
    )
    .unwrap();

    let rail = nav_rail(
        NavRailOptions::new("console-rail", "Primary navigation")
            .destination(
                NavDestination::new("nav-console", "Console", console_href.clone(), MaterialSymbol::Dashboard)
                    .active(true),
            )
            .destination(
                NavDestination::new("nav-feedback", "Feedback", feedback_href.clone(), MaterialSymbol::Mail)
                    .badge("1"),
            )
            .destination(
                NavDestination::new("nav-home", "Home", root_href, MaterialSymbol::Home),
            ),
    )
    .unwrap();

    let drawer = nav_drawer(
        NavDrawerOptions::modal("console-drawer", "Console navigation")
            .kind(NavDrawerKind::Modal)
            .section(
                NavDrawerSection::new([
                    NavDestination::new("drw-console", "Console", console_href.clone(), MaterialSymbol::Dashboard)
                        .active(true),
                    NavDestination::new("drw-feedback", "Feedback", feedback_href.clone(), MaterialSymbol::Send),
                ])
                .heading("Routes"),
            ),
    )
    .unwrap();

    // 2. Feedback: Banner, Chips, Badge, Snackbar
    let status_banner = banner(
        BannerOptions::new("console-banner", "All 11 Surface Material 3 HTML families active.")
            .title("Surface Light-DOM Kit")
            .severity(BannerSeverity::Info),
    );

    let chips_view = chip_group(
        ChipGroupOptions::new("console-chips", "Platform tags")
            .chip(
                chip(
                    ChipOptions::new("chip-ssr", "SSR")
                        .kind(ChipKind::Filter)
                        .selected(true)
                        .action(ChipAction::Submit(SubmitAction::new())),
                )
                .unwrap(),
            )
            .chip(
                chip(
                    ChipOptions::new("chip-wc", "Light-DOM")
                        .kind(ChipKind::Input)
                        .icon(MaterialSymbol::Apps)
                        .action(ChipAction::Link(console_href))
                        .remove(ChipRemoveAction::Submit(SubmitAction::new())),
                )
                .unwrap(),
            ),
    );
    let badge_view = badge(BadgeOptions::label("11").accessible_name("11 families"));

    let toast = snackbar(
        SnackbarOptions::new("console-snackbar", "Configuration synced.")
            .dismissible(true),
    );

    // 3. Buttons, Text Field, Checkbox, Selection (Switch, Radio Group, Select)
    let baseline_btn = baseline_button(
        BaselineButtonOptions::new(
            "baseline-demo",
            "Baseline link",
            ButtonAction::Link(feedback_href.clone()),
        )
        .appearance(ButtonAppearance::Outlined),
    );
    let live_field = text_field(
        TextFieldOptions::new("console-bio", "bio", "Release notes")
            .appearance(TextFieldAppearance::Outlined)
            .lines(TextFieldLines::Grow)
            .value("Initial rollout")
            .counter(120),
    );
    let check_indeterminate = checkbox(
        CheckboxOptions::new("console-check", "agree", "Require review approval")
            .state(CheckboxState::Indeterminate)
            .supporting_text("Upgrades to indeterminate IDL state."),
    );
    let auto_switch = switch(
        SwitchOptions::new("console-switch", "autosync", "Auto-sync deployments")
            .checked(true)
            .icons(true),
    );
    let env_radios = radio_group(
        RadioGroupOptions::new("console-env", "env", "Target environment")
            .orientation(RadioOrientation::Horizontal)
            .option(RadioOption::new("env-uat", "uat", "UAT"))
            .option(RadioOption::new("env-prod", "prod", "Production"))
            .selected_value("uat"),
    );
    let region_select = select(
        SelectOptions::new("console-region", "region", "Cluster region")
            .appearance(SelectAppearance::Outlined)
            .option("tw", "Taiwan (asia-east1)")
            .group(
                "APAC",
                [
                    SelectOption::new("sg", "Singapore (asia-southeast1)"),
                    SelectOption::new("jp", "Tokyo (asia-northeast1)"),
                ],
            )
            .selected_value("tw"),
    );

    // 4. Menu
    let action_menu = menu(
        MenuOptions::new(
            "console-menu",
            button(
                ButtonOptions::new(
                    "console-menu-trigger",
                    "Row actions",
                    ButtonAction::Command(WeaveHandler::noop()),
                )
                .appearance(ButtonAppearance::Tonal)
                .size(ButtonSize::Small)
                .trailing_icon(MaterialSymbol::MoreVert),
            )
            .unwrap(),
        )
        .label("Cluster actions")
        .placement(MenuPlacement::BottomStart)
        .item(
            MenuItem::new("Open feedback", MenuItemAction::Link(feedback_href))
                .leading_icon(MaterialSymbol::OpenInNew),
        )
        .divider()
        .item(
            MenuItem::new("Inspect logs", MenuItemAction::Command(WeaveHandler::noop()))
                .leading_icon(MaterialSymbol::Description),
        )
        .item(
            MenuItem::new("Drain node", MenuItemAction::Command(WeaveHandler::noop()))
                .disabled(true),
        ),
    );

    // 5. Data Table (selectable with [data-sm-select-all] & [data-sm-row-select])
    let row_cb_1 = view! {
        <input id="row-sel-1" type="checkbox" aria-label="Select api-gateway"/>
    };
    let row_cb_2 = view! {
        <input id="row-sel-2" type="checkbox" aria-label="Select spec-platform"/>
    };
    let services_table = table(
        TableOptions::new("console-table", "Platform services")
            .show_caption(true)
            .density(TableDensity::Dense)
            .selectable(true)
            .column(TableColumn::new("service", "Service").sort(TableSort::Ascending))
            .column(TableColumn::new("status", "Status"))
            .column(TableColumn::new("p99", "P99 (ms)").align(TableAlign::End))
            .row(
                TableRow::new(
                    "svc-1",
                    [
                        view! { "api-gateway" },
                        view! { "Healthy" },
                        view! { "18" },
                    ],
                )
                .selection(row_cb_1),
            )
            .row(
                TableRow::new(
                    "svc-2",
                    [
                        view! { "spec-platform" },
                        view! { "Healthy" },
                        view! { "24" },
                    ],
                )
                .selection(row_cb_2),
            ),
    )
    .unwrap();

    // 6. Tabs
    let console_tabs = tabs(
        TabsOptions::new("console-tabs", "Console views")
            .appearance(TabsAppearance::Primary)
            .active_index(0)
            .tab(
                TabItem::new(
                    "overview",
                    "Services",
                    view! {
                        <p>"Interactive selectable table upgraded by <surface-table>:"</p>
                        {services_table}
                    },
                )
                .icon(MaterialSymbol::List),
            )
            .tab(
                TabItem::new(
                    "controls",
                    "Form controls",
                    view! {
                        <div class="console-field-stack">
                            {live_field}
                            {check_indeterminate}
                            {auto_switch}
                            {env_radios}
                            {region_select}
                        </div>
                    },
                )
                .icon(MaterialSymbol::Tune)
                .badge("5"),
            )
            .tab(
                TabItem::new("archived", "Archived", view! { <p>"Disabled tab"</p> })
                    .disabled(true),
            ),
    );

    // 7. Dialog
    let confirm_dialog = dialog(
        DialogOptions::new("console-dialog", "Promote release?")
            .icon(MaterialSymbol::Bolt)
            .supporting_text("This promotes the verified artifact digest to production.")
            .body(view! {
                <p>"Controlled natively by <dialog> and <surface-dialog> without WASM."</p>
            })
            .action(
                button(
                    ButtonOptions::new(
                        "dialog-cancel-btn",
                        "Cancel",
                        ButtonAction::Command(WeaveHandler::noop()),
                    )
                    .appearance(ButtonAppearance::Text)
                    .data("data-sm-dialog-close", "cancel"),
                )
                .unwrap(),
            )
            .action(
                button(
                    ButtonOptions::new(
                        "dialog-confirm-btn",
                        "Confirm",
                        ButtonAction::Command(WeaveHandler::noop()),
                    )
                    .appearance(ButtonAppearance::Filled)
                    .data("data-sm-dialog-close", "confirm"),
                )
                .unwrap(),
            ),
    );

    // 8. Card hosting Weave v0.3/v0.4 interactive islands
    let islands_card = card(
        CardOptions::new("islands-card")
            .kind(CardKind::Outlined)
            .heading_level(2),
        CardContent::new()
            .title("Weave Islands: True Hydration, <Show>, <For>, shared_signal & #[server]")
            .body(view! {
                <ConsoleControls initial_notes=notes/>
                <ConsoleSummary/>
            }),
    );

    let quick_card = card(
        CardOptions::new("quick-card")
            .kind(CardKind::Filled)
            .heading_level(2),
        CardContent::new()
            .title("Quick actions, chips & menu")
            .body(view! {
                <div class="console-row">
                    {action_menu}
                    {baseline_btn}
                    {badge_view}
                </div>
                {chips_view}
            }),
    );

    let main_content = view! {
        <div class="console-stack">
            {status_banner}
            <div class="console-grid">
                {quick_card}
                {islands_card}
            </div>
            {console_tabs}
            {confirm_dialog}
            {toast}
        </div>
    };

    let scaffold = app_scaffold(
        AppScaffoldOptions::new("console-scaffold", main_content)
            .top_bar(bar)
            .navigation(view! { {rail} {drawer} }),
    );

    view! {
        <Head>
            <title>"Surface Console"</title>
            <SurfaceStyles base_path=base.clone()/>
            <SurfaceScripts base_path=base/>
            {theme_style(0x00_6A_6A)}
            <style>{CONSOLE_CSS}</style>
        </Head>
        {scaffold}
    }
}
