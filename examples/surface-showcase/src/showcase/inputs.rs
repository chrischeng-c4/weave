//! Selection, input, and search showcase section: text field, checkbox, switch,
//! radio, radio group, select, slider, scroll field, and search combobox.

use weave::{View, view};
use weave_surface::{
    CheckboxOptions, CheckboxState, Href, MaterialSymbol, RadioGroupOptions, RadioOption,
    RadioOptions, RadioOrientation, ScrollFieldKind, ScrollFieldOptions, ScrollFieldSize,
    SearchKind, SearchOptions, SearchSuggestion, SearchSuggestionAction, SelectAppearance,
    SelectOption, SelectOptions, SliderOptions, SliderSize, SwitchOptions, TextFieldAppearance,
    TextFieldLines, TextFieldOptions, checkbox, radio, radio_group, scroll_field, search, select,
    slider, switch, text_field,
};

pub fn form_controls_panel(feedback_href: &Href) -> View {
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
    let standalone_radio = radio(RadioOptions::new(
        "console-radio-solo",
        "canary_mode",
        "instant",
        "Instant canary promotion",
    ));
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
    let traffic_slider = slider(
        SliderOptions::new("console-slider", "traffic", "Canary weight (%)")
            .range(0.0, 100.0)
            .value(25.0)
            .step(25.0)
            .size(SliderSize::Medium)
            .value_text("25%"),
    );
    let replicas_scroll = scroll_field(
        ScrollFieldOptions::new(
            "console-scroll-num",
            "replicas",
            "Replica count",
            ScrollFieldKind::Numeric {
                min: 1,
                max: 12,
                step: 1,
                value: 3,
                unit: Some("pods"),
            },
        )
        .size(ScrollFieldSize::Small)
        .looping(true),
    );
    let cmd_search = search(
        SearchOptions::new("console-search", "cmd_q", "Search commands")
            .kind(SearchKind::Bar)
            .placeholder("Filter services or actions...")
            .suggestion(
                SearchSuggestion::new(
                    "sr-opt-theme",
                    "Theme tokens",
                    SearchSuggestionAction::SelectValue("Theme tokens"),
                )
                .leading_icon(MaterialSymbol::Palette),
            )
            .suggestion(SearchSuggestion::new(
                "sr-opt-feedback",
                "Open feedback form",
                SearchSuggestionAction::Link(feedback_href.clone()),
            )),
    );

    view! {
        <div class="console-field-stack">
            {cmd_search}
            {live_field}
            {check_indeterminate}
            {auto_switch}
            {standalone_radio}
            {env_radios}
            {region_select}
            {traffic_slider}
            {replicas_scroll}
        </div>
    }
}
