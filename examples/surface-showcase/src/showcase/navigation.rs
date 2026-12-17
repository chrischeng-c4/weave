//! Navigation and bars showcase section: top app bar, nav rail, nav drawer,
//! bottom nav bar, and floating toolbar.

use weave::{View, view};
use weave_surface::{
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, Href, IconButtonOptions,
    MaterialSymbol, NavBarLayout, NavBarOptions, NavDestination, NavDrawerKind, NavDrawerOptions,
    NavDrawerSection, NavRailOptions, ToolbarKind, ToolbarOptions, ToolbarOrientation,
    ToolbarPalette, TopAppBarAppearance, TopAppBarOptions, WeaveHandler, button, icon_button,
    nav_bar, nav_drawer, nav_rail, toolbar, top_app_bar,
};

pub fn build_top_bar() -> View {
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

    top_app_bar(
        TopAppBarOptions::new("console-bar", "Platform Console")
            .appearance(TopAppBarAppearance::Small)
            .elevated(true)
            .leading(drawer_toggle)
            .action(open_dialog_btn),
    )
    .unwrap()
}

pub fn build_navigation(console_href: &Href, feedback_href: &Href, root_href: &Href) -> View {
    let rail = nav_rail(
        NavRailOptions::new("console-rail", "Primary navigation")
            .destination(
                NavDestination::new(
                    "nav-console",
                    "Console",
                    console_href.clone(),
                    MaterialSymbol::Dashboard,
                )
                .active(true),
            )
            .destination(
                NavDestination::new(
                    "nav-feedback",
                    "Feedback",
                    feedback_href.clone(),
                    MaterialSymbol::Mail,
                )
                .badge("1"),
            )
            .destination(NavDestination::new(
                "nav-home",
                "Home",
                root_href.clone(),
                MaterialSymbol::Home,
            )),
    );

    let drawer = nav_drawer(
        NavDrawerOptions::modal("console-drawer", "Console navigation")
            .kind(NavDrawerKind::Modal)
            .section(
                NavDrawerSection::new([
                    NavDestination::new(
                        "drw-console",
                        "Console",
                        console_href.clone(),
                        MaterialSymbol::Dashboard,
                    )
                    .active(true),
                    NavDestination::new(
                        "drw-feedback",
                        "Feedback",
                        feedback_href.clone(),
                        MaterialSymbol::Send,
                    ),
                ])
                .heading("Routes"),
            ),
    );

    let bottom_nav = nav_bar(
        NavBarOptions::new("console-nav-bar", "Quick routes")
            .layout(NavBarLayout::Vertical)
            .destination(
                NavDestination::new(
                    "nb-console",
                    "Console",
                    console_href.clone(),
                    MaterialSymbol::Dashboard,
                )
                .active(true),
            )
            .destination(NavDestination::new(
                "nb-feedback",
                "Feedback",
                feedback_href.clone(),
                MaterialSymbol::Mail,
            ))
            .destination(NavDestination::new(
                "nb-home",
                "Home",
                root_href.clone(),
                MaterialSymbol::Home,
            )),
    );

    view! { {rail} {drawer} {bottom_nav} }
}

pub fn build_toolbar() -> View {
    toolbar(
        ToolbarOptions::new("console-toolbar", "Canvas tools")
            .kind(ToolbarKind::Floating)
            .palette(ToolbarPalette::Vibrant)
            .orientation(ToolbarOrientation::Horizontal)
            .item(
                icon_button(IconButtonOptions::new(
                    "tb-edit",
                    "Edit",
                    MaterialSymbol::Edit,
                    ButtonAction::Command(WeaveHandler::noop()),
                ))
                .unwrap(),
            )
            .item(
                icon_button(IconButtonOptions::new(
                    "tb-refresh",
                    "Refresh",
                    MaterialSymbol::Refresh,
                    ButtonAction::Command(WeaveHandler::noop()),
                ))
                .unwrap(),
            ),
    )
    .unwrap()
}
