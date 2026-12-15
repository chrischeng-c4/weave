use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Csp, Head, HeadProps, PageRequest, Security, View, render, view};
use weave_surface::{
    AppScaffoldOptions, BadgeOptions, BannerOptions, BannerSeverity, ButtonAction,
    ButtonAppearance, ButtonOptions, ButtonSize, COMBINED_CSS_HASH, CardContent, CardKind,
    CardOptions, CheckboxOptions, CheckboxState, ChipAction, ChipGroupOptions, ChipKind,
    ChipOptions, DialogOptions, ELEMENTS_JS_HASH, Href, MaterialSymbol, MenuItem, MenuItemAction,
    MenuOptions, NavDestination, NavDrawerOptions, NavDrawerSection, NavRailOptions,
    RadioGroupOptions, RadioOption, SelectOptions, SnackbarOptions, SubmitAction, SurfaceScripts,
    SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, SwitchOptions, TabItem, TableColumn,
    TableOptions, TableRow, TabsOptions, TextFieldAppearance, TextFieldLines, TextFieldOptions,
    TopAppBarOptions, WeaveHandler, WeaveHost, app_scaffold, assets_router, badge, banner, button,
    card, checkbox, chip, chip_group, css_href, dialog, elements_js_href, event_name, menu,
    nav_drawer, nav_rail, on_event, radio_group, select, snackbar, switch, table, tabs, text_field,
    theme_style, to_view, top_app_bar,
};

fn assert_send<T: Send>() {}

#[test]
fn weave_host_nodes_and_handlers_are_send_on_server() {
    assert_send::<WeaveHost>();
    assert_send::<WeaveHandler>();
    assert_send::<weave_surface::html::Node<WeaveHost>>();
    assert_send::<View>();
}

#[test]
fn event_names_cover_all_surface_events() {
    use weave_surface::html::Event;
    assert_eq!(event_name(Event::Click), Some("click"));
    assert_eq!(event_name(Event::Input), Some("input"));
    assert_eq!(event_name(Event::Change), Some("change"));
    assert_eq!(event_name(Event::Submit), Some("submit"));
    assert_eq!(event_name(Event::Close), Some("close"));
    assert_eq!(event_name(Event::Toggle), Some("toggle"));
    assert_eq!(event_name(Event::KeyDown), Some("keydown"));
}

#[test]
fn to_view_escapes_once_and_preserves_textarea_leading_newline() {
    let nasty = "<b>&\"'";
    let email = text_field(
        TextFieldOptions::new("f-email", "email", "Email")
            .value(nasty)
            .error(nasty),
    )
    .expect("valid text field");
    let email_html = render(email).html;
    assert!(email_html.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(email_html.contains("&lt;b&gt;&amp;\"'"));
    assert!(!email_html.contains("&amp;lt;"));
    assert!(email_html.contains("aria-invalid=\"true\""));

    let msg = text_field(
        TextFieldOptions::new("f-msg", "message", "Message")
            .lines(TextFieldLines::Grow)
            .value("\nfirst line"),
    )
    .expect("valid textarea");
    let msg_html = render(msg).html;
    // Weave adds one extra `\n` immediately after `<textarea ...>` when the
    // value begins with `\n` so HTML parsers preserve the leading line break.
    assert!(
        msg_html.contains(">\n\nfirst line</textarea>"),
        "expected preserved leading newline in textarea: {msg_html}"
    );
}

#[test]
fn href_helpers_respect_base_path() {
    let expected_css = format!("/_surface/surface-material.{COMBINED_CSS_HASH}.css");
    let expected_js = format!("/_surface/surface-elements.{ELEMENTS_JS_HASH}.js");

    assert_eq!(css_href(""), expected_css);
    assert_eq!(css_href("/"), expected_css);
    assert_eq!(
        css_href("/demo-platform"),
        format!("/demo-platform{expected_css}")
    );
    assert_eq!(
        css_href("/demo-platform/"),
        format!("/demo-platform{expected_css}")
    );
    assert_eq!(css_href("demo/sub/"), format!("/demo/sub{expected_css}"));

    assert_eq!(elements_js_href(""), expected_js);
    assert_eq!(
        elements_js_href("/demo-platform"),
        format!("/demo-platform{expected_js}")
    );
}

#[test]
fn styles_and_scripts_components_render_in_head() {
    let doc = view! {
        <html>
            <head>
                <SurfaceStyles base_path="/demo"/>
                <SurfaceScripts base_path="/demo"/>
            </head>
            <body>
                <p>"hi"</p>
            </body>
        </html>
    };
    let html = render(doc).html;
    assert!(html.contains(&format!(
        "<link rel=\"stylesheet\" href=\"{}\">",
        css_href("/demo")
    )));
    assert!(html.contains(&format!(
        "<script type=\"module\" src=\"{}\"></script>",
        elements_js_href("/demo")
    )));
}

#[tokio::test]
async fn assets_router_serves_hashed_css_and_js_with_immutable_cache() {
    let router = assets_router();

    let css_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(css_href(""))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(css_resp.status(), StatusCode::OK);
    assert_eq!(
        css_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        css_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let css_bytes = css_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        std::str::from_utf8(&css_bytes).unwrap(),
        weave_surface::html::COMBINED_CSS
    );

    let js_resp = router
        .oneshot(
            Request::builder()
                .uri(elements_js_href(""))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_resp.status(), StatusCode::OK);
    assert_eq!(
        js_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        js_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let js_bytes = js_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        std::str::from_utf8(&js_bytes).unwrap(),
        weave_surface::html::ELEMENTS_JS
    );
}

#[tokio::test]
async fn theme_style_is_hashed_by_weave_csp_and_assets_work_under_base_path() {
    let app = App::new()
        .base_path_nested("/demo-platform")
        .security(Security::new().csp(Csp::new()))
        .merge(assets_router())
        .route("/page", |req: PageRequest| async move {
            let base = req.base_path().to_owned();
            view! {
                <html>
                    <head>
                        <Head>
                            <SurfaceStyles base_path=base/>
                            {theme_style(0x00_6A_6A)}
                        </Head>
                    </head>
                    <body><p>"Themed"</p></body>
                </html>
            }
        })
        .into_router();

    let page_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/demo-platform/page")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page_resp.status(), StatusCode::OK);
    let csp = page_resp
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.contains("style-src 'self' 'sha256-"),
        "expected hashed theme <style> in CSP: {csp}"
    );
    let body = String::from_utf8(
        page_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains(&css_href("/demo-platform")));
    assert!(body.contains("--md-sys-color-primary"));

    let css_resp = app
        .oneshot(
            Request::builder()
                .uri(css_href("/demo-platform"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(css_resp.status(), StatusCode::OK);
}

#[test]
fn all_eleven_component_families_render_through_weave_view() {
    let cmd_btn = button(
        ButtonOptions::new("cmd-btn", "Run", ButtonAction::Command(on_event(|_| {})))
            .appearance(ButtonAppearance::Filled)
            .size(ButtonSize::Small)
            .leading_icon(MaterialSymbol::PlayArrow),
    )
    .unwrap();

    let field = text_field(
        TextFieldOptions::new("tf", "q", "Query")
            .appearance(TextFieldAppearance::Outlined)
            .on_input(WeaveHandler::noop()),
    )
    .unwrap();

    let cb = checkbox(
        CheckboxOptions::new("cb", "cb", "Accept")
            .state(CheckboxState::Indeterminate)
            .on_change(WeaveHandler::noop()),
    )
    .unwrap();

    let sw = switch(SwitchOptions::new("sw", "sw", "Auto-sync").checked(true)).unwrap();
    let rg = radio_group(
        RadioGroupOptions::new("rg", "env", "Environment")
            .option(RadioOption::new("env-uat", "uat", "UAT"))
            .option(RadioOption::new("env-prod", "prod", "Prod"))
            .selected_value("uat"),
    )
    .unwrap();
    let sel = select(SelectOptions::new("sel", "region", "Region").option("tw", "Taiwan")).unwrap();

    let form_card = card(
        CardOptions::new("c1").kind(CardKind::Outlined),
        CardContent::new()
            .title("Controls")
            .body(view! { {field} {cb} {sw} {rg} {sel} {cmd_btn} }),
    )
    .unwrap();

    let dlg = dialog(
        DialogOptions::new("dlg", "Confirm")
            .supporting_text("Continue?")
            .body(view! { <p>"Details"</p> }),
    )
    .unwrap();

    let m = menu(
        MenuOptions::new(
            "m1",
            button(ButtonOptions::new(
                "m1-trig",
                "Menu",
                ButtonAction::Command(WeaveHandler::noop()),
            ))
            .unwrap(),
        )
        .item(MenuItem::new(
            "Docs",
            MenuItemAction::Link(Href::new("/docs").unwrap()),
        )),
    )
    .unwrap();

    let t = tabs(TabsOptions::new("t1", "Sections").tab(TabItem::new(
        "a",
        "Overview",
        view! { <p>"A"</p> },
    )))
    .unwrap();

    let tbl = table(
        TableOptions::new("tbl", "Services")
            .column(TableColumn::new("name", "Name"))
            .row(TableRow::new("r1", [view! { "api" }])),
    )
    .unwrap();

    let chips = chip_group(
        ChipGroupOptions::new("cg", "Tags").chip(
            chip(
                ChipOptions::new("ch1", "Rust")
                    .kind(ChipKind::Filter)
                    .action(ChipAction::Submit(SubmitAction::new())),
            )
            .unwrap(),
        ),
    )
    .unwrap();

    let bdg = badge(BadgeOptions::label("3")).unwrap();
    let sb = snackbar(SnackbarOptions::new("sb", "Saved.").dismissible(true)).unwrap();
    let bnr =
        banner(BannerOptions::new("bnr", "Ready.").severity(BannerSeverity::Success)).unwrap();

    let nav = view! {
        {nav_rail(NavRailOptions::new("nr", "Rail").destination(
            NavDestination::new("d1", "Home", Href::new("/").unwrap(), MaterialSymbol::Home)
                .active(true),
        ))}
        {nav_drawer(NavDrawerOptions::modal("nd", "Drawer").section(
            NavDrawerSection::new([NavDestination::new(
                "d2",
                "Console",
                Href::new("/console").unwrap(),
                MaterialSymbol::Dashboard,
            )]),
        ))}
    };

    let page = app_scaffold(
        AppScaffoldOptions::new(
            "shell",
            view! { {bnr} {form_card} {t} {tbl} {m} {chips} {bdg} {dlg} {sb} },
        )
        .top_bar(top_app_bar(TopAppBarOptions::new("bar", "Showcase")).unwrap())
        .navigation(nav),
    )
    .unwrap();

    // Direct Node<WeaveHost> -> View conversion works too.
    let raw_node = surface_material_html::badge::<WeaveHost>(BadgeOptions::dot()).unwrap();
    let ico = weave_surface::icon(MaterialSymbol::Home);
    let base_btn = weave_surface::baseline_button(weave_surface::BaselineButtonOptions::new(
        "base-btn",
        "Baseline",
        ButtonAction::Command(WeaveHandler::noop()),
    ))
    .unwrap();
    let standalone_radio = weave_surface::radio(weave_surface::RadioOptions::new(
        "rad-1", "choice", "opt-a", "Option A",
    ))
    .unwrap();
    let combined = view! { {page} {to_view(raw_node)} {ico} {base_btn} {standalone_radio} };
    let html = render(combined).html;

    for marker in [
        "<surface-button",
        "<surface-text-field",
        "<surface-card",
        "<surface-checkbox",
        "<surface-switch",
        "<fieldset",
        "<surface-select",
        "<surface-dialog",
        "<surface-menu",
        "<surface-tabs",
        "<surface-table",
        "<header id=\"bar\"",
        "<nav id=\"nr\"",
        "<surface-drawer",
        "sm-chip-group",
        "sm-badge",
        "<surface-snackbar",
        "sm-banner",
    ] {
        assert!(html.contains(marker), "missing {marker} in rendered HTML");
    }
}
