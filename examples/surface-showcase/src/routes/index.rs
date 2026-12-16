//! `/`: index page linking to `/feedback` and `/console`.

use weave::{Head, HeadProps, PageRequest, View, view};
use weave_surface::{
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, CardContent, CardKind, CardOptions,
    Href, MaterialSymbol, SurfaceStyles, SurfaceStylesProps, button, card,
};

const APP_CSS: &str = r#"
@layer app-base, surface-material;
@layer app-base {
  *, *::before, *::after { box-sizing: border-box; }
  body {
    margin: 0;
    padding: 2rem 1rem;
    font-family: var(--md-ref-typeface-plain, system-ui, sans-serif);
    background-color: var(--md-sys-color-background, Canvas);
    color: var(--md-sys-color-on-background, CanvasText);
  }
  .home-shell {
    max-inline-size: 36rem;
    margin-inline: auto;
  }
  .home-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    margin-block-start: 0.75rem;
  }
}
"#;

pub async fn page(request: PageRequest) -> View {
    let base = request.base_path().to_owned();
    let feedback_href = Href::new(&request.href("/feedback")).expect("valid feedback href");
    let console_href = Href::new(&request.href("/console")).expect("valid console href");

    let feedback_btn = button(
        ButtonOptions::new("go-feedback", "Feedback acceptance page", ButtonAction::Link(feedback_href))
            .appearance(ButtonAppearance::Filled)
            .size(ButtonSize::Small)
            .leading_icon(MaterialSymbol::Send),
    );
    let console_btn = button(
        ButtonOptions::new("go-console", "Full 40-family console", ButtonAction::Link(console_href))
            .appearance(ButtonAppearance::Tonal)
            .size(ButtonSize::Small)
            .leading_icon(MaterialSymbol::Dashboard),
    );

    let overview = card(
        CardOptions::new("showcase-home")
            .kind(CardKind::Outlined)
            .heading_level(1),
        CardContent::new()
            .title("Weave + Surface Material 3 Showcase")
            .supporting("Choose either the strict zero-JS feedback acceptance page or the full 40-family interactive console.")
            .body(view! {
                <div class="home-actions">
                    {feedback_btn}
                    {console_btn}
                </div>
            }),
    );

    view! {
        <Head>
            <title>"Surface Showcase"</title>
            <SurfaceStyles base_path=base/>
            <style>{APP_CSS}</style>
        </Head>
        <main class="home-shell">
            {overview}
        </main>
    }
}
