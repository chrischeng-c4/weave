//! `/console`: comprehensive Material 3 HTML showcase covering all 40 Surface
//! component families, live Density (`0..-3`) & Motion (`Expressive|Standard`)
//! switching, all 25 Light-DOM Web Components (`<SurfaceScripts/>`), custom
//! seed theme (`theme_style`), Weave `base_path`, `#[server]` RPC, True
//! Hydration, `<Show>`, `<For>`, and cross-island `shared_signal`.

use weave::{Head, HeadProps, PageRequest, View, view};
use weave_surface::{
    AppScaffoldOptions, CardContent, CardKind, CardOptions, Href, MaterialSymbol, SurfaceScripts,
    SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, TabItem, TabsAppearance, TabsOptions,
    app_scaffold, card, tabs, theme_style,
};

use crate::islands::console_controls::{ConsoleControls, ConsoleControlsProps};
use crate::islands::console_summary::{ConsoleSummary, ConsoleSummaryProps};
use crate::islands::theme_controls::{ThemeControls, ThemeControlsProps};
use crate::showcase::{actions, containment, feedback, inputs, navigation, pickers};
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
    max-inline-size: 68rem;
  }
  .console-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 17rem), 1fr));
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
  .theme-controls-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.75rem 1rem;
    border-radius: 0.75rem;
    background-color: var(--md-sys-color-surface-container-low, Canvas);
    border: 1px solid var(--md-sys-color-outline-variant, CanvasText);
  }
  .theme-controls-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }
  .theme-controls-label {
    font-size: 0.875rem;
    color: var(--md-sys-color-on-surface-variant, CanvasText);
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
  .console-footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding-block-start: 0.75rem;
    border-block-start: 1px solid var(--md-sys-color-outline-variant, CanvasText);
  }
}

/* The drawer trigger works in both layouts. Keep one persistent navigation. */
#console-side-sheet { max-inline-size: 100%; }
#console-nav-bar { display: none; }
@media (max-width: 56rem) {
  html { scroll-padding-block-end: 5rem; }
  .sm-scaffold__body { flex-direction: column; }
  .sm-scaffold__nav {
    order: 1;
    position: sticky;
    inset-block-end: 0;
    z-index: 1;
  }
  #console-rail { display: none; }
  #console-nav-bar { display: flex; }
  /* A reserved scrollbar can leave less than 288px inside the main padding. */
  #console-snackbar { min-inline-size: min(288px, 100%); }
}
@media (max-width: 22.5rem) {
  #console-bar { padding-inline: 8px; column-gap: 8px; }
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

    let bar = navigation::build_top_bar();
    let nav_region = navigation::build_navigation(&console_href, &feedback_href, &root_href);
    let floating_toolbar = navigation::build_toolbar();

    let status_banner = feedback::status_banner();
    let (chips_view, badge_view) = feedback::chips_and_badge(&console_href);
    let progress_row = feedback::progress_and_loading_row();
    let services_table = feedback::services_table();
    let toast = feedback::sync_snackbar();

    let actions_panel = actions::actions_card(&feedback_href);
    let form_panel = inputs::form_controls_panel(&feedback_href);
    let action_menu = containment::action_menu(&feedback_href);
    let edge_menu = containment::edge_menu();
    let confirm_dialog = containment::confirm_dialog();
    let containment_card = containment::containment_panel(&feedback_href);
    let pickers_panel = pickers::pickers_card();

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
                TabItem::new("controls", "Form controls", form_panel)
                    .icon(MaterialSymbol::Tune)
                    .badge("9"),
            )
            .tab(
                TabItem::new("archived", "Archived", view! { <p>"Disabled tab"</p> })
                    .disabled(true),
            ),
    );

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
            .title("Quick menu, toolbar, progress & chips")
            .body(view! {
                <div class="console-row">
                    {action_menu}
                    {floating_toolbar}
                    {badge_view}
                </div>
                {progress_row}
                {chips_view}
            }),
    );

    let main_content = view! {
        <div class="console-stack">
            <ThemeControls/>
            {status_banner}
            {actions_panel}
            <div class="console-grid">
                {quick_card}
                {islands_card}
            </div>
            {console_tabs}
            {containment_card}
            {pickers_panel}
            {toast}
            <footer class="console-footer">
                <span class="theme-controls-label">"Viewport edge-flip probe"</span>
                {edge_menu}
            </footer>
            {confirm_dialog}
        </div>
    };

    let scaffold = app_scaffold(
        AppScaffoldOptions::new("console-scaffold", main_content)
            .top_bar(bar)
            .navigation(nav_region),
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
