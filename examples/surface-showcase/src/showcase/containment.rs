//! Containment and overlay showcase section: menu (with typeahead & Escape restore),
//! dialog (with embedded tooltip for Escape layer isolation), bottom sheet, side sheet,
//! carousel, divider, list, and rich tooltip.

use weave::{View, view};
use weave_surface::{
    BottomSheetOptions, ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, CardContent,
    CardKind, CardOptions, CarouselItem, CarouselLayout, CarouselOptions, DialogOptions,
    DividerInset, DividerOptions, Href, ListItem, ListItemAction, ListOptions, ListSelection,
    ListStyle, MaterialSymbol, MenuItem, MenuItemAction, MenuOptions, MenuPlacement, SheetKind,
    SideSheetEdge, SideSheetOptions, TooltipKind, TooltipOptions, TooltipPlacement, WeaveHandler,
    bottom_sheet, button, card, carousel, dialog, divider, list, menu, side_sheet, tooltip,
};

pub fn action_menu(feedback_href: &Href) -> View {
    menu(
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
            MenuItem::new("Open feedback", MenuItemAction::Link(feedback_href.clone()))
                .leading_icon(MaterialSymbol::OpenInNew),
        )
        .divider()
        .item(
            MenuItem::new(
                "Inspect logs",
                MenuItemAction::Command(WeaveHandler::noop()),
            )
            .leading_icon(MaterialSymbol::Description),
        )
        .item(
            MenuItem::new(
                "Promote canary",
                MenuItemAction::Command(WeaveHandler::noop()),
            )
            .leading_icon(MaterialSymbol::Bolt),
        )
        .item(
            MenuItem::new(
                "Reload config",
                MenuItemAction::Command(WeaveHandler::noop()),
            )
            .leading_icon(MaterialSymbol::Tune),
        )
        .item(
            MenuItem::new(
                "Restart pods",
                MenuItemAction::Command(WeaveHandler::noop()),
            )
            .leading_icon(MaterialSymbol::Refresh),
        )
        .item(
            MenuItem::new("Drain node", MenuItemAction::Command(WeaveHandler::noop()))
                .disabled(true),
        ),
    )
    .unwrap()
}

pub fn confirm_dialog() -> View {
    let inner_tooltip = tooltip(
        TooltipOptions::new(
            "dialog-inner-tip",
            button(
                ButtonOptions::new(
                    "dialog-tip-trigger",
                    "Digest info",
                    ButtonAction::Command(WeaveHandler::noop()),
                )
                .appearance(ButtonAppearance::Outlined)
                .size(ButtonSize::Small)
                .leading_icon(MaterialSymbol::Info),
            )
            .unwrap(),
            "SHA-256 verified release digest.",
        )
        .kind(TooltipKind::Plain)
        .placement(TooltipPlacement::Bottom),
    );

    dialog(
        DialogOptions::new("console-dialog", "Promote release?")
            .icon(MaterialSymbol::Bolt)
            .supporting_text("This promotes the verified artifact digest to production.")
            .body(view! {
                <p>"Controlled natively by <dialog> and <surface-dialog> without WASM."</p>
                <div class="console-row">
                    {inner_tooltip}
                </div>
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
    )
    .unwrap()
}

pub fn containment_panel(feedback_href: &Href) -> View {
    let rich_tip = tooltip(
        TooltipOptions::new(
            "console-rich-tip",
            button(
                ButtonOptions::new(
                    "rich-tip-trigger",
                    "Shortcuts",
                    ButtonAction::Command(WeaveHandler::noop()),
                )
                .appearance(ButtonAppearance::Outlined)
                .size(ButtonSize::Small),
            )
            .unwrap(),
            "Use Arrow keys for roving focus and Escape to dismiss inner overlays first.",
        )
        .kind(TooltipKind::Rich)
        .subhead("Keyboard navigation"),
    );

    let open_sheet_btn = button(
        ButtonOptions::new(
            "open-filter-sheet",
            "Open bottom sheet",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(ButtonAppearance::Tonal)
        .size(ButtonSize::Small)
        .data("data-sm-sheet-open", "console-bottom-sheet"),
    );

    let b_sheet = bottom_sheet(
        BottomSheetOptions::new("console-bottom-sheet", "Filter services")
            .show_drag_handle(true)
            .body(view! { <p>"Modal bottom sheet upgraded by <surface-sheet>."</p> }),
    );
    let s_sheet = side_sheet(
        SideSheetOptions::standard("console-side-sheet", "Cluster Inspector")
            .kind(SheetKind::Standard)
            .edge(SideSheetEdge::End)
            .body(view! { <p>"Standard side sheet inspector details."</p> }),
    );
    let gallery = carousel(
        CarouselOptions::new("console-carousel", "Release highlights")
            .layout(CarouselLayout::Hero)
            .item(CarouselItem::new(
                "slide-1",
                "Density Scale",
                view! { <p>"Two-tier density (0 to -3) with fine/coarse hit targets."</p> },
            ))
            .item(CarouselItem::new(
                "slide-2",
                "M3 Expressive Motion",
                view! { <p>"Spring spatial/effects presets with reduced-motion fallback."</p> },
            )),
    );
    let section_divider = divider(DividerOptions::new().inset(DividerInset::Middle));
    let activity_list = list(
        ListOptions::new("console-list", "Recent deployments")
            .style(ListStyle::Expressive)
            .selection(ListSelection::Single)
            .dividers(true)
            .item(
                ListItem::new("li-deploy", "api-gateway v2.4.1")
                    .overline("PRODUCTION")
                    .supporting_text("Rolled out cleanly across 3 zones.")
                    .selected(true),
            )
            .item(
                ListItem::new("li-feedback", "Review feedback queue")
                    .action(ListItemAction::Link(feedback_href.clone())),
            ),
    );

    card(
        CardOptions::new("containment-40-card")
            .kind(CardKind::Outlined)
            .heading_level(2),
        CardContent::new()
            .title("Containment & Overlays (Sheets, Carousel, List, Divider & Tooltip)")
            .body(view! {
                <div class="console-row">
                    {open_sheet_btn}
                    {rich_tip}
                </div>
                {section_divider}
                {activity_list}
                {gallery}
                {s_sheet}
                {b_sheet}
            }),
    )
    .unwrap()
}

pub fn edge_menu() -> View {
    menu(
        MenuOptions::new(
            "edge-menu",
            button(
                ButtonOptions::new(
                    "edge-menu-trigger",
                    "Footer actions",
                    ButtonAction::Command(WeaveHandler::noop()),
                )
                .appearance(ButtonAppearance::Outlined)
                .size(ButtonSize::Small)
                .trailing_icon(MaterialSymbol::MoreVert),
            )
            .unwrap(),
        )
        .label("Footer actions")
        .placement(MenuPlacement::BottomStart)
        .item(MenuItem::new(
            "Audit events",
            MenuItemAction::Command(WeaveHandler::noop()),
        ))
        .item(MenuItem::new(
            "Cluster health",
            MenuItemAction::Command(WeaveHandler::noop()),
        ))
        .item(MenuItem::new(
            "Export snapshot",
            MenuItemAction::Command(WeaveHandler::noop()),
        ))
        .item(MenuItem::new(
            "Release notes",
            MenuItemAction::Command(WeaveHandler::noop()),
        )),
    )
    .unwrap()
}
