//! Feedback, progress, chips, badges, snackbar, and selectable data table builders.

use weave::{View, view};
use weave_surface::{
    BadgeOptions, BannerOptions, BannerSeverity, ChipAction, ChipGroupOptions, ChipKind,
    ChipOptions, ChipRemoveAction, Href, LoadingIndicatorKind, LoadingIndicatorOptions,
    MaterialSymbol, ProgressIndicatorOptions, ProgressShape, SnackbarOptions, SubmitAction,
    TableAlign, TableColumn, TableDensity, TableOptions, TableRow, TableSort, badge, banner, chip,
    chip_group, circular_progress, linear_progress, loading_indicator, snackbar, table,
};

pub fn status_banner() -> View {
    banner(
        BannerOptions::new(
            "console-banner",
            "All 40 Surface Material 3 HTML families active with live Density & Motion.",
        )
        .title("Surface Light-DOM Kit (40 Families)")
        .severity(BannerSeverity::Info),
    )
    .unwrap()
}

pub fn chips_and_badge(console_href: &Href) -> (View, View) {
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
                        .action(ChipAction::Link(console_href.clone()))
                        .remove(ChipRemoveAction::Submit(SubmitAction::new())),
                )
                .unwrap(),
            ),
    )
    .unwrap();
    let badge_view = badge(BadgeOptions::label("40").accessible_name("40 families")).unwrap();
    (chips_view, badge_view)
}

pub fn progress_and_loading_row() -> View {
    let linear = linear_progress(
        ProgressIndicatorOptions::new("console-linear-progress", "Rollout progress")
            .shape(ProgressShape::Wavy)
            .value(0.72)
            .value_text("72% deployed"),
    );
    let circular = circular_progress(
        ProgressIndicatorOptions::circular("console-circular-progress", "Syncing metrics")
            .value(0.65),
    );
    let loader = loading_indicator(
        LoadingIndicatorOptions::new("console-loading", "Fetching cluster state")
            .kind(LoadingIndicatorKind::Contained),
    );
    view! {
        <div class="console-row">
            {linear}
            {circular}
            {loader}
        </div>
    }
}

pub fn services_table() -> View {
    let row_cb_1 = view! {
        <input id="row-sel-1" type="checkbox" aria-label="Select api-gateway"/>
    };
    let row_cb_2 = view! {
        <input id="row-sel-2" type="checkbox" aria-label="Select spec-platform"/>
    };
    table(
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
                    [view! { "api-gateway" }, view! { "Healthy" }, view! { "18" }],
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
    .unwrap()
}

pub fn sync_snackbar() -> View {
    snackbar(SnackbarOptions::new("console-snackbar", "Configuration synced.").dismissible(true))
        .unwrap()
}
