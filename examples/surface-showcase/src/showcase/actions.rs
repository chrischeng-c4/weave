//! Actions showcase section: button, baseline button, icon button, segmented button,
//! button group, split button, FAB, extended FAB, and FAB menu.

use weave::{View, view};
use weave_surface::{
    BaselineButtonOptions, ButtonAction, ButtonAppearance, ButtonGroupItem, ButtonGroupKind,
    ButtonGroupOptions, ButtonGroupSelection, ButtonOptions, ButtonSize, CardContent, CardKind,
    CardOptions, ExtendedFabOptions, FabMenuItem, FabMenuOptions, FabOptions, FabPalette, FabSize,
    Href, IconButtonAppearance, IconButtonOptions, IconButtonShape, IconButtonSize, MaterialSymbol,
    MenuItem, MenuItemAction, MenuPlacement, SegmentAction, SegmentItem, SegmentedButtonOptions,
    SegmentedSelection, SplitButtonAppearance, SplitButtonOptions, WeaveHandler, baseline_button,
    button, button_group, card, extended_fab, fab, fab_menu, icon_button, segmented_button,
    split_button,
};

pub fn actions_card(feedback_href: &Href) -> View {
    let probe_btn = button(
        ButtonOptions::new(
            "density-probe-btn",
            "Density probe",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(ButtonAppearance::Filled)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Tune),
    );
    let baseline_btn = baseline_button(
        BaselineButtonOptions::new(
            "baseline-demo",
            "Baseline link",
            ButtonAction::Link(feedback_href.clone()),
        )
        .appearance(ButtonAppearance::Outlined),
    );
    let icon_btn = icon_button(
        IconButtonOptions::new(
            "console-icon-btn",
            "Pin cluster",
            MaterialSymbol::Star,
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .selected_icon(MaterialSymbol::Favorite)
        .appearance(IconButtonAppearance::Tonal)
        .size(IconButtonSize::Medium)
        .shape(IconButtonShape::Round)
        .selected(false),
    );
    let segmented = segmented_button(
        SegmentedButtonOptions::new("console-segmented", "Rollout strategy")
            .selection(SegmentedSelection::Single)
            .segment(
                SegmentItem::new(
                    "seg-alpha",
                    "Alpha",
                    SegmentAction::Command(WeaveHandler::noop()),
                )
                .selected(true),
            )
            .segment(SegmentItem::new(
                "seg-beta",
                "Beta",
                SegmentAction::Command(WeaveHandler::noop()),
            ))
            .segment(SegmentItem::new(
                "seg-gamma",
                "Gamma",
                SegmentAction::Command(WeaveHandler::noop()),
            )),
    );
    let btn_group = button_group(
        ButtonGroupOptions::new("console-btn-group", "Density preview mode")
            .kind(ButtonGroupKind::Connected)
            .size(ButtonSize::Small)
            .selection(ButtonGroupSelection::Single)
            .item(
                ButtonGroupItem::new(
                    "bg-list",
                    "List",
                    ButtonAction::Command(WeaveHandler::noop()),
                )
                .selected(true),
            )
            .item(ButtonGroupItem::new(
                "bg-grid",
                "Grid",
                ButtonAction::Command(WeaveHandler::noop()),
            )),
    );
    let split_btn = split_button(
        SplitButtonOptions::new(
            "console-split-btn",
            "Deploy",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .appearance(SplitButtonAppearance::Filled)
        .icon(MaterialSymbol::Send)
        .menu_label("Deploy targets")
        .placement(MenuPlacement::BottomEnd)
        .item(MenuItem::new(
            "Deploy staging",
            MenuItemAction::Command(WeaveHandler::noop()),
        ))
        .item(MenuItem::new(
            "Deploy canary",
            MenuItemAction::Link(feedback_href.clone()),
        )),
    );
    let action_fab = fab(FabOptions::new(
        "console-fab",
        "New job",
        MaterialSymbol::Add,
        ButtonAction::Command(WeaveHandler::noop()),
    )
    .size(FabSize::Standard)
    .palette(FabPalette::PrimaryContainer));
    let ext_fab = extended_fab(
        ExtendedFabOptions::new(
            "console-extended-fab",
            "Create release",
            ButtonAction::Command(WeaveHandler::noop()),
        )
        .icon(MaterialSymbol::Edit)
        .expanded(true),
    );
    let speed_dial = fab_menu(
        FabMenuOptions::new("console-fab-menu", "Quick create", MaterialSymbol::Add)
            .entry(FabMenuItem::new(
                "New spec",
                MaterialSymbol::Description,
                ButtonAction::Command(WeaveHandler::noop()),
            ))
            .entry(FabMenuItem::new(
                "Upload bundle",
                MaterialSymbol::Upload,
                ButtonAction::Command(WeaveHandler::noop()),
            )),
    );

    card(
        CardOptions::new("actions-40-card")
            .kind(CardKind::Outlined)
            .heading_level(2),
        CardContent::new()
            .title("Actions (8 MD3 families)")
            .supporting("Button, Icon Button, Segmented Button, Button Group, Split Button, FAB, Extended FAB & FAB Menu.")
            .body(view! {
                <div class="console-row">
                    {probe_btn}
                    {baseline_btn}
                    {icon_btn}
                    {split_btn}
                </div>
                <div class="console-row">
                    {segmented}
                    {btn_group}
                </div>
                <div class="console-row">
                    {action_fab}
                    {ext_fab}
                    {speed_dial}
                </div>
            }),
    )
    .unwrap()
}
