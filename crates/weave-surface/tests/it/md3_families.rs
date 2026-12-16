use weave::{View, render, view};
use weave_surface::{
    AppScaffoldOptions, BadgeOptions, BannerOptions, BannerSeverity, BaselineButtonOptions,
    BottomSheetOptions, ButtonAction, ButtonAppearance, ButtonGroupItem, ButtonGroupKind,
    ButtonGroupOptions, ButtonGroupSelection, ButtonOptions, ButtonSize, CalendarDate, CardContent,
    CardKind, CardOptions, CarouselItem, CarouselLayout, CarouselOptions, CheckboxOptions,
    CheckboxState, ChipAction, ChipGroupOptions, ChipKind, ChipOptions, DatePickerOptions,
    DateRangePickerOptions, Density, DialogOptions, DividerInset, DividerOptions,
    DockedDatePickerOptions, ExtendedFabOptions, FabMenuItem, FabMenuOptions, FabOptions,
    FabPalette, FabSize, Href, IconButtonAppearance, IconButtonOptions, ListItem, ListItemAction,
    ListOptions, ListSelection, ListStyle, LoadingIndicatorKind, LoadingIndicatorOptions,
    MaterialSymbol, MenuItem, MenuItemAction, MenuOptions, NavBarLayout, NavBarOptions,
    NavDestination, NavDrawerOptions, NavDrawerSection, NavRailOptions, ProgressIndicatorOptions,
    ProgressShape, RadioGroupOptions, RadioOption, RadioOptions, ScrollFieldKind,
    ScrollFieldOptions, SearchKind, SearchOptions, SearchSuggestion, SearchSuggestionAction,
    SegmentAction, SegmentItem, SegmentedButtonOptions, SegmentedSelection, SelectOptions,
    SideSheetEdge, SideSheetOptions, SliderOptions, SnackbarOptions, SplitButtonAppearance,
    SplitButtonOptions, SubmitAction, SwitchOptions, TabItem, TableColumn, TableOptions, TableRow,
    TabsOptions, TextFieldAppearance, TextFieldOptions, TimeClockFormat, TimePickerMode,
    TimePickerOptions, ToolbarKind, ToolbarOptions, TooltipKind, TooltipOptions, TopAppBarOptions,
    WeaveHandler, WeaveHost, app_scaffold, badge, banner, baseline_button, bottom_sheet, button,
    button_group, card, carousel, checkbox, chip, chip_group, circular_progress, date_picker,
    date_range_picker, dialog, divider, docked_date_picker, extended_fab, fab, fab_menu, icon,
    icon_button, linear_progress, list, loading_indicator, menu, nav_bar, nav_drawer, nav_rail,
    on_event, progress_indicator, radio, radio_group, scroll_field, search, segmented_button,
    select, side_sheet, slider, snackbar, split_button, switch, table, tabs, text_field,
    time_picker, to_view, to_views, toolbar, tooltip, top_app_bar,
};

fn build_actions() -> View {
    let b = button(
        ButtonOptions::new("cmd-btn", "Run", ButtonAction::Command(on_event(|_| {})))
            .appearance(ButtonAppearance::Filled)
            .size(ButtonSize::Small)
            .density(Density::Compact),
    );
    let bb = baseline_button(BaselineButtonOptions::new(
        "base-btn",
        "Base",
        ButtonAction::Command(WeaveHandler::noop()),
    ));
    let ib = icon_button(
        IconButtonOptions::new(
            "ib-1",
            "Favorite",
            MaterialSymbol::Favorite,
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(IconButtonAppearance::Tonal)
        .selected(true),
    );
    let seg = segmented_button(
        SegmentedButtonOptions::new("seg-1", "Mode")
            .selection(SegmentedSelection::Single)
            .segment(
                SegmentItem::new("seg-a", "A", SegmentAction::Command(WeaveHandler::noop()))
                    .selected(true),
            )
            .segment(SegmentItem::new(
                "seg-b",
                "B",
                SegmentAction::Command(WeaveHandler::noop()),
            )),
    );
    let bg = button_group(
        ButtonGroupOptions::new("bg-1", "Align")
            .kind(ButtonGroupKind::Connected)
            .selection(ButtonGroupSelection::Single)
            .item(
                ButtonGroupItem::new("bg-l", "L", ButtonAction::Command(WeaveHandler::noop()))
                    .selected(true),
            )
            .item(ButtonGroupItem::new(
                "bg-r",
                "R",
                ButtonAction::Command(WeaveHandler::noop()),
            )),
    );
    let sb = split_button(
        SplitButtonOptions::new(
            "sb-1",
            "Deploy",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(SplitButtonAppearance::Filled)
        .item(MenuItem::new(
            "Canary",
            MenuItemAction::Command(WeaveHandler::noop()),
        )),
    );
    let f = fab(FabOptions::new(
        "fab-1",
        "New",
        MaterialSymbol::Add,
        ButtonAction::Command(WeaveHandler::noop()),
    )
    .size(FabSize::Standard)
    .palette(FabPalette::PrimaryContainer));
    let ef = extended_fab(
        ExtendedFabOptions::new(
            "efab-1",
            "Create",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .icon(MaterialSymbol::Edit),
    );
    let fm = fab_menu(
        FabMenuOptions::new("fm-1", "Quick", MaterialSymbol::Add).entry(FabMenuItem::new(
            "Item",
            MaterialSymbol::Description,
            ButtonAction::Command(WeaveHandler::noop()),
        )),
    );
    let ico = icon(MaterialSymbol::Home);
    view! { {b} {bb} {ib} {seg} {bg} {sb} {f} {ef} {fm} {ico} }
}

fn build_inputs() -> View {
    let tf = text_field(
        TextFieldOptions::new("tf-1", "q", "Query")
            .appearance(TextFieldAppearance::Outlined)
            .on_input(WeaveHandler::noop()),
    );
    let cb = checkbox(
        CheckboxOptions::new("cb-1", "cb", "Accept")
            .state(CheckboxState::Indeterminate)
            .on_change(WeaveHandler::noop()),
    );
    let sw = switch(SwitchOptions::new("sw-1", "sw", "Auto").checked(true));
    let rad = radio(RadioOptions::new("rad-1", "single", "a", "One"));
    let rg = radio_group(
        RadioGroupOptions::new("rg-1", "env", "Env")
            .option(RadioOption::new("rg-u", "uat", "UAT"))
            .option(RadioOption::new("rg-p", "prod", "Prod"))
            .selected_value("uat"),
    );
    let sel = select(SelectOptions::new("sel-1", "reg", "Region").option("tw", "Taiwan"));
    let sl = slider(
        SliderOptions::new("sl-1", "vol", "Volume")
            .range(0.0, 100.0)
            .value(50.0)
            .step(10.0),
    );
    let cg = chip_group(
        ChipGroupOptions::new("cg-1", "Tags").chip(
            chip(
                ChipOptions::new("ch-1", "Rust")
                    .kind(ChipKind::Filter)
                    .action(ChipAction::Submit(SubmitAction::new())),
            )
            .unwrap(),
        ),
    );
    let sf = scroll_field(ScrollFieldOptions::new(
        "sf-1",
        "qty",
        "Qty",
        ScrollFieldKind::Numeric {
            min: 1,
            max: 10,
            step: 1,
            value: 3,
            unit: None,
        },
    ));
    let sr = search(
        SearchOptions::new("sr-1", "search", "Search")
            .kind(SearchKind::Bar)
            .suggestion(SearchSuggestion::new(
                "sr-opt",
                "Theme",
                SearchSuggestionAction::SelectValue("Theme"),
            )),
    );
    view! { {tf} {cb} {sw} {rad} {rg} {sel} {sl} {cg} {sf} {sr} }
}

fn build_containment_and_pickers() -> View {
    let crd = card(
        CardOptions::new("c1").kind(CardKind::Outlined),
        CardContent::new()
            .title("Card")
            .body(view! { <p>"Body"</p> }),
    );
    let dlg = dialog(DialogOptions::new("dlg-1", "Confirm").body(view! { <p>"OK?"</p> }));
    let mnu = menu(
        MenuOptions::new(
            "m1",
            button(ButtonOptions::new(
                "m1-btn",
                "Menu",
                ButtonAction::Command(WeaveHandler::noop()),
            ))
            .unwrap(),
        )
        .item(MenuItem::new(
            "Docs",
            MenuItemAction::Link(Href::new("/docs").unwrap()),
        )),
    );
    let bs =
        bottom_sheet(BottomSheetOptions::new("bs-1", "Filters").body(view! { <p>"Sheet"</p> }));
    let ss = side_sheet(
        SideSheetOptions::standard("ss-1", "Inspector")
            .edge(SideSheetEdge::End)
            .body(view! { <p>"Side"</p> }),
    );
    let car = carousel(
        CarouselOptions::new("car-1", "Gallery")
            .layout(CarouselLayout::Hero)
            .item(CarouselItem::new("car-s1", "One", view! { <p>"1"</p> })),
    );
    let div = divider(DividerOptions::new().inset(DividerInset::Middle));
    let lst = list(
        ListOptions::new("lst-1", "Inbox")
            .style(ListStyle::Expressive)
            .selection(ListSelection::Single)
            .item(
                ListItem::new("li-1", "Deploy")
                    .action(ListItemAction::Command(WeaveHandler::noop())),
            ),
    );
    let tip = tooltip(
        TooltipOptions::new("tip-1", view! { <span>"Help"</span> }, "More details")
            .kind(TooltipKind::Plain),
    );
    let d1 = CalendarDate::new(2026, 12, 16).unwrap();
    let d2 = CalendarDate::new(2026, 12, 20).unwrap();
    let dp = date_picker(DatePickerOptions::new("dp-1", "d", "Date").value(d1));
    let ddp = docked_date_picker(DockedDatePickerOptions::new("ddp-1", "dd", "Due").value(d1));
    let drp = date_range_picker(
        DateRangePickerOptions::new("drp-1", "s", "e", "Trip").range(Some(d1), Some(d2)),
    );
    let tp = time_picker(
        TimePickerOptions::new("tp-1", "t", "Alarm")
            .mode(TimePickerMode::Dial)
            .format(TimeClockFormat::Hour24)
            .time(9, 30),
    );
    view! { {crd} {dlg} {mnu} {bs} {ss} {car} {div} {lst} {tip} {dp} {ddp} {drp} {tp} }
}

#[test]
fn all_40_md3_families_render_through_weave_surface_builders() {
    let home = Href::new("/").unwrap();
    let more = Href::new("/more").unwrap();
    let nav = view! {
        {nav_rail(NavRailOptions::new("nr-1", "Rail").destination(
            NavDestination::new("nr-h", "Home", home.clone(), MaterialSymbol::Home).active(true),
        ))}
        {nav_bar(NavBarOptions::new("nb-1", "Bottom")
            .layout(NavBarLayout::Horizontal)
            .destination(NavDestination::new("nb-h", "Home", home.clone(), MaterialSymbol::Home))
            .destination(NavDestination::new("nb-m", "More", more, MaterialSymbol::Apps)))}
        {nav_drawer(NavDrawerOptions::modal("nd-1", "Drawer").section(
            NavDrawerSection::new([NavDestination::new("nd-h", "Home", home, MaterialSymbol::Home)]),
        ))}
    };
    let t = tabs(TabsOptions::new("t1", "Views").tab(TabItem::new("a", "A", view! { <p>"A"</p> })));
    let tb = toolbar(
        ToolbarOptions::new("tb-1", "Tools")
            .kind(ToolbarKind::Floating)
            .item(view! { <button type="button">"Cut"</button> }),
    );
    let bdg = badge(BadgeOptions::label("40"));
    let bnr = banner(BannerOptions::new("bnr-1", "All 40 ready").severity(BannerSeverity::Success));
    let snk = snackbar(SnackbarOptions::new("snk-1", "Saved").dismissible(true));
    let lp = linear_progress(
        ProgressIndicatorOptions::new("lp-1", "Sync")
            .shape(ProgressShape::Wavy)
            .value(0.5),
    );
    let cp = circular_progress(ProgressIndicatorOptions::new("cp-1", "Wait"));
    let pi = progress_indicator(ProgressIndicatorOptions::circular("pi-1", "Build").value(0.75));
    let ld = loading_indicator(
        LoadingIndicatorOptions::new("ld-1", "Loading").kind(LoadingIndicatorKind::Contained),
    );
    let tbl = table(
        TableOptions::new("tbl-1", "Services")
            .column(TableColumn::new("name", "Name"))
            .row(TableRow::new("r1", [view! { "api" }])),
    );
    let raw = to_view(surface_material_html::badge::<WeaveHost>(BadgeOptions::dot()).unwrap());
    let raw_many =
        to_views([surface_material_html::divider::<WeaveHost>(DividerOptions::new()).unwrap()]);

    let page = app_scaffold(
        AppScaffoldOptions::new(
            "shell-40",
            view! {
                {build_actions()}
                {build_inputs()}
                {build_containment_and_pickers()}
                {t} {tb} {bdg} {bnr} {snk} {lp} {cp} {pi} {ld} {tbl} {raw} {raw_many}
            },
        )
        .top_bar(top_app_bar(TopAppBarOptions::new("bar-1", "40 Families")).unwrap())
        .navigation(nav),
    )
    .unwrap();

    let html = render(page).html;
    for tag in [
        "<surface-button",
        "<surface-icon-button",
        "<surface-segmented-button",
        "<surface-button-group",
        "<surface-split-button",
        "<surface-fab-menu",
        "<surface-text-field",
        "<surface-checkbox",
        "<surface-switch",
        "<surface-select",
        "<surface-slider",
        "<surface-scroll-field",
        "<surface-search",
        "<surface-card",
        "<surface-dialog",
        "<surface-menu",
        "<surface-sheet",
        "<surface-carousel",
        "<surface-list",
        "<surface-tooltip",
        "<surface-tabs",
        "<surface-toolbar",
        "<surface-drawer",
        "<surface-snackbar",
        "<surface-table",
        "<surface-date-picker",
        "<surface-time-picker",
        "sm-fab",
        "sm-divider",
        "sm-nav-bar",
        "sm-nav-rail",
        "sm-app-bar",
        "sm-chip-group",
        "sm-badge",
        "sm-banner",
        "sm-progress",
        "sm-loading",
        "data-sm-density=\"-2\"",
    ] {
        assert!(
            html.contains(tag),
            "missing {tag} in rendered 40-family HTML"
        );
    }
}
