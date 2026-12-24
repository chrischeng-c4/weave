# ADR 0013: Material 3 HTML bridge (`weave-surface`)

Status: accepted (2026-12-14)

## Context

Weave apps need a cohesive Material 3 component library that renders on the server, works with progressive enhancement, and stays aligned with the [Surface](https://github.com/chrischeng-c4/surface) design system.
At the same time, `weave` and `weave-view` must remain independent of any component library, and web apps have two distinct performance profiles: content/form/admin pages that prioritize SEO and small payloads, and high-frequency interactive surfaces (canvases, editors, dense real-time tools).

## Decisions

1. **Separate bridge crate.** `weave-surface` depends on `weave-view`, `weave-reactive`, `surface-material-tokens`, and `surface-material-html` (plus optional `axum` behind the `ssr` feature). `weave` does not depend on `weave-surface`.
2. **`WeaveHost` and zero-double-escape conversion.**
   - `WeaveHost` implements `surface_material_html::Host` with `Slot = weave_view::View` and `Handler = WeaveHandler`.
   - `WeaveHandler` boxes `FnMut(weave_view::Event)` on `wasm32` and compiles to a zero-sized `Send` stub on the server so pages stay `Send`.
   - `to_view` and `to_views` convert `surface_material_html::Node<WeaveHost>` directly into `weave_view::View`, passing `Node::Text` straight to `View::Text` so Weave's renderer escapes text exactly once.
   - Ergonomic component wrappers (`button`, `text_field`, `card`, `checkbox`, `switch`, `radio_group`, `select`, `dialog`, `menu`, `tabs`, `table`, `top_app_bar`, `nav_rail`, `nav_drawer`, `app_scaffold`, `chip`, `badge`, `snackbar`, `banner`, `icon`) specialize `WeaveHost` and return `Option<View>` (or `View` for `icon`) for direct interpolation in `view!`.
3. **Hashed static assets via `assets_router()`.** Behind `cfg(feature = "ssr")`, `weave_surface::assets_router()` serves two embedded assets with `cache-control: public, max-age=31536000, immutable`:
   - `/_surface/surface-material.<COMBINED_MIN_CSS_HASH>.css`
   - `/_surface/surface-elements.<ELEMENTS_MIN_JS_HASH>.js`

   Since v0.18.0 these are the small files of Surface: the same rules and code without comments and indentation. After v0.20.0 the small script also has no extra spaces and has short local names; its exports and all names that a page can use are the same. The full files grew with each release, and a browser needs no comment. To read them, take the files of the same Surface tag.
   Apps mount it with `app().merge(weave_surface::assets_router())`. When the app uses `App::base_path_nested`, Weave nests the merged router automatically. Non-`ssr` (`wasm32`) builds omit the router and static CSS/JS payloads.
4. **Head helpers and CSP-safe seed theming.**
   - `<SurfaceStyles base_path=.../>` (`css_href`) emits `<link rel="stylesheet" href="...">`.
   - `<SurfaceScripts base_path=.../>` (`elements_js_href`) emits `<script type="module" src="...">` for Surface's Light-DOM Custom Elements. Zero-JS pages omit `<SurfaceScripts/>`.
   - `theme_style(seed)` emits an inline `<style>` generated from a `0xRRGGBB` seed color via `theme_css_from_seed`. Weave automatically SHA-256 hashes it into `Content-Security-Policy` under `Csp::new()`.
5. **Two-track web model.** Weave + Surface supports two complementary tracks without forcing one onto the other:
   - **Track 1 (HTML + Light-DOM Web Components):** `weave-surface` renders semantic Material 3 HTML on the server and progressively enhances interactive widgets (dialogs, menus, tabs, tables, drawers, snackbars) with Light-DOM Custom Elements and selective Weave islands. Use this for SEO pages, forms, documentation, and standard web apps.
   - **Track 2 (WASM/WebGPU Canvas):** For high-frequency rendering (design canvases, terminals, editors), mount a Surface GPU canvas inside a Weave island using `on:mount` and `on_cleanup` ([ADR 0007](0007-island-mount-hook.md)).

## Alternatives

- **Render `surface-material-html` to an HTML string and inject raw HTML.** Raw HTML injection bypasses Weave's `View` tree, breaks island hydration and event binding, and risks double escaping or XSS. Converting `Node<WeaveHost>` to `View` keeps one escaping boundary and full hydration support.
- **Shadow DOM Web Components.** Shadow DOM complicates SSR, breaks native `<form>` participation without extra ElementInternals plumbing, and isolates page styles. Light-DOM Custom Elements hydrate directly over SSR HTML and work cleanly with progressive forms.
- **Bundle `weave-surface` into `weave`.** That would force Material 3 and Surface dependencies onto every Weave app.

## Consequences

- `examples/surface-showcase` validates both zero-JS SSR (`/feedback`) and full 11-family interactive Material 3 with islands (`/console`), including under `App::base_path_nested`.
- Apps must pass `request.base_path()` to `<SurfaceStyles>` and `<SurfaceScripts>` when hosted under a subpath.
- Surface CSS and Light-DOM JS are version-locked to the `surface-material-html` crate revision in `Cargo.lock` and cache-busted automatically by their content hashes.

## Stitch design references

- [Weave Design](https://stitch.withgoogle.com/projects/7181128358703087547) (`projects/7181128358703087547`):
  - `94279ab0fad84688933b44b71a5fc081` — *Surface Material HTML — 11 Families & Light-DOM Web Components*
  - `cfd9599db11b4301a4b33fe8d7c92cb8` — *Weave + Surface Showcase (`/demo-platform/console`)*
- [Surface Design](https://stitch.withgoogle.com/projects/6811023535439388917) (`projects/6811023535439388917`): canvas Material 3 component audits across 37 families.
