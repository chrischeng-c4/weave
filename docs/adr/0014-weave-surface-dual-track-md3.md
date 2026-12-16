# ADR 0014: dual-track Material Design 3 bridge (`weave-surface` HTML + Desktop)

Status: accepted (2026-12-16) — extends [ADR 0013](0013-weave-surface-bridge.md) and builds alongside [ADR 0008](0008-desktop-bridge.md).

## Context

Weave targets two application surfaces:

1. **Web (SSR + Islands):** server-rendered HTML with progressive enhancement and selective `wasm32` islands ([ADR 0001](0001-ssr-islands.md), [ADR 0012](0012-true-hydration-and-v04-reactivity.md)).
2. **Desktop:** native applications keeping state in `weave-reactive` signals and rendering through `surface-app` via `weave-desktop` ([ADR 0008](0008-desktop-bridge.md)).

[Surface](https://github.com/faberline/surface) now provides **40 Material Design 3 (M3 Expressive default) component families** across both HTML/Light-DOM Web Components (`surface-material-html`) and GPU Canvas (`surface-material`), backed by a single token crate (`surface-material-tokens`) defining HCT color roles, typography, shape, elevation, M3 Expressive spatial/effects springs, the two-tier Density scale (`0..-3` at `-4dp` per step), `TargetMode::Auto`, and shared 40-family metrics.

[ADR 0013](0013-weave-surface-bridge.md) introduced `weave-surface` as an HTML-only bridge covering 11 component families. That left two gaps:

- Web apps lacked ergonomic `WeaveHost` builders for the remaining 29 MD3 families and standardized Density / Motion attributes.
- Desktop apps (such as `hangar` and `examples/desktop`) had to wire `surface-material` manually on top of `weave-desktop`, duplicating theme setup, viewport-clamped menu placement, typeahead, focus restoration, segmented controls, banners, tooltips, snackbars, and search state.

At the same time, two architectural boundaries must stay intact:

- Web builds using `weave-surface` must pull in **zero** Canvas, Taffy, wgpu, or `surface-app` dependencies.
- `weave-desktop` must remain thin and component-agnostic ([ADR 0008](0008-desktop-bridge.md)): it depends only on `surface-app` and `weave-reactive`, never on `surface-material`.

## Decisions

### 1. Unified dual-track crate behind additive Cargo features

`weave-surface` unifies both bridges under explicit feature flags:

```toml
[features]
default = ["html"]
html = ["dep:surface-material-html", "dep:weave-view"]
ssr = ["html", "dep:axum"]
desktop = ["dep:surface", "dep:surface-app", "dep:surface-material", "dep:weave-desktop"]
```

- **Default (`html`):** keeps backward compatibility for existing web apps and preserves a clean `wasm32-unknown-unknown` / SSR compile graph with zero Canvas, Taffy, or wgpu dependencies.
- **`ssr`:** enables `assets_router()` (serving content-hashed Surface CSS and `surface-elements.js` under `/_surface/`) on top of `html`.
- **`desktop`:** enables `weave_surface::desktop` for native apps (`default-features = false, features = ["desktop"]`) with zero `surface-material-html`, `weave-view`, or `axum` dependencies.
- `weave` still does not depend on `weave-surface`, and `weave-desktop` remains free of `surface-material` or widget wrappers.

### 2. HTML track (`feature = "html"`): 40-family MD3 coverage and UX attributes

The `html` track retains `WeaveHost`, single-escape `to_view` / `to_views`, `base_path`-aware `<SurfaceStyles>` / `<SurfaceScripts>`, CSP-hashed `theme_style(seed)`, and `ssr` `assets_router()` from [ADR 0013](0013-weave-surface-bridge.md), and expands it to full 40-family MD3 parity:

- **Ergonomic `WeaveHost` builders across all 40 MD3 families (7 categories):**
  - **Actions (8):** `button`, `icon_button`, `segmented_button`, `button_group`, `split_button`, `fab`, `extended_fab`, `fab_menu`
  - **Selection & Inputs (8):** `text_field`, `checkbox`, `radio_group`, `switch`, `select`, `slider`, `chip`, `scroll_field`
  - **Menus & Search (2):** `menu`, `search`
  - **Containment & Overlays (8):** `card`, `dialog`, `bottom_sheet`, `side_sheet`, `carousel`, `divider`, `list`, `tooltip`
  - **Navigation & Bars (6):** `top_app_bar`, `nav_bar`, `nav_rail`, `nav_drawer`, `tabs`, `toolbar` (plus `app_scaffold`)
  - **Communication & Data (6):** `badge`, `banner`, `snackbar`, `progress_indicator`, `loading_indicator`, `table`
  - **Pickers (2):** `date_picker` (Date, DateRange, Docked), `time_picker` (Dial, Input, Scroll)
- **Density & Motion attributes:** exposes helpers and typed attributes for container-cascading and per-component Density (`data-sm-density="0|-1|-2|-3"` mapping `Standard`, `Comfortable`, `Compact`, `Dense`) and Motion scheme (`data-sm-motion="expressive|standard"`, defaulting to M3 Expressive with automatic `@media (prefers-reduced-motion: reduce)` zero-overshoot fallback).
- **Shared Web UX guarantees:** pairs with Surface's CSP-safe Light-DOM custom elements (`surface-elements.js`, zero `eval`, zero HTML string injection, zero inline style writes) providing zero-JS progressive semantic fallback, `@media (pointer: fine)` vs `@media (pointer: coarse)` 48x48dp hit-target handling, `:focus-visible` 3px ring isolation, WAI-ARIA APG roving `tabindex`, 500ms menu/select typeahead, viewport collision flip, modal focus trap, Escape layer isolation, and focus restoration.

### 3. Desktop track (`weave_surface::desktop`, `feature = "desktop"`): reactive theme and UX controllers

`weave_surface::desktop` bridges `surface-material`, `surface-app`, `surface`, `weave-desktop`, and `weave-reactive` into composable desktop MD3 building blocks:

- **`DesktopTheme`:** wraps `surface_material::Theme` with reactive `Density` (`Signal<Density>` / configured density `Standard = 0`, `Comfortable = -1`, `Compact = -2`, `Dense = -3`), `TargetMode::Auto` (compact fine-pointer hit boxes on desktop, 48x48dp accessible hit boxes on coarse touch pointers), and `MotionScheme::Expressive` by default (with `MotionScheme::Standard` opt-in and OS Reduce Motion zero-overshoot fallback).
- **Stateful reactive MD3 UX controllers** backed by `weave-reactive` signals and `weave_desktop::Action`:
  - **`MenuState` & `ContextMenuState`:** manage anchored and pointer-coordinate menus using `CommandMenuMeasurement` and `surface-material`'s `place_menu` viewport edge flip (`Below <-> Above`, `Trailing <-> Leading`) + safe inset clamping, keyboard roving arrows/`Home`/`End` (skipping disabled items), a 500ms prefix typeahead buffer, and mandatory focus restoration (`restore_focus_to`) on `Escape` or dismissal.
  - **`SegmentedControl`:** ergonomic reactive builder for 2-state, 3-state, and multi-select MD3 `SegmentedButton` controls bound to `weave_desktop::action`, with roving `ArrowLeft`/`ArrowRight`/`Home`/`End`, `:focus-visible` 3px focus ring, and Expressive press corner morphing.
  - **`BannerView`:** MD3 `Banner` wrapper with severity role colors, leading icon, multi-line body text, 1–2 action buttons, dismiss action, and Compact/Expressive styling.
  - **`TooltipState`:** hover/focus delayed tooltip visibility, viewport collision flip, and Escape layer isolation (closing a tooltip without closing an underlying modal dialog).
  - **`SnackbarQueue`:** reactive FIFO snackbar queue managing display duration, optional action callback, and dismissal.
  - **`SearchState`:** reactive query text, filtered candidates, and keyboard selection (`ArrowDown`/`ArrowUp`/`Enter`/`Escape`) for MD3 Search Bar and Search View overlays.

### 4. Module layout and workspace policy constraints (`weave/ddd.toml`)

Weave enforces two static architecture rules that shape `weave-surface`'s internal layout:

- **`clippy::mod_module_files = "deny"`:** `mod.rs` files are forbidden across the workspace; every submodule uses `foo.rs` + `foo/*.rs`.
- **File size budget (`size_warn = 400`, `size_error = 1000` in `weave/ddd.toml`):** every `.rs` file in `weave-surface` must stay strictly under 400 lines. Both tracks therefore split cleanly by functional category:
  - HTML builders (`cfg(feature = "html")`): `src/components.rs` plus `src/components/{actions,inputs,containment,navigation,feedback,pickers}.rs`.
  - Desktop controllers (`cfg(feature = "desktop")`): `src/desktop.rs` plus `src/desktop/{theme,menu,segmented,banner,tooltip,snackbar,search}.rs`.
- **Single Surface revision rule:** as documented in [ADR 0008](0008-desktop-bridge.md), desktop consumers must pin all `surface*` and `weave*` crates to the same Surface URL/revision (or matching `[patch]` paths) so `surface-material` and `surface-app` types unify in one Cargo dependency graph.

## Alternatives

- **Create a separate `weave-surface-desktop` crate.** Splitting HTML and Desktop Material 3 bridges into two crates fragments docs, token re-exports, and versioning even though both expose the same Surface MD3 system to Weave. Additive Cargo features keep compile graphs completely disjoint while giving users one crate (`weave-surface`).
- **Add Material 3 helpers directly to `weave-desktop`.** Violates [ADR 0008](0008-desktop-bridge.md): `weave-desktop` must depend only on `surface-app` and `weave-reactive` so non-Material desktop apps do not inherit `surface-material`.
- **Leave desktop apps to hand-roll `surface-material` overlays and controls.** Duplicates window-edge clamping, leaves menus without viewport flip, typeahead, or focus restoration, and drifts from Surface's shared MD3 UX contract.

## Consequences

- Default web consumers (`weave-surface` with `default = ["html"]` or `features = ["ssr"]`) keep zero Canvas/Taffy/wgpu dependencies and full `wasm32-unknown-unknown` support.
- Desktop consumers (`default-features = false, features = ["desktop"]`) gain reactive `DesktopTheme` and reusable MD3 UX controllers without bloating `weave-desktop`.
- `examples/surface-showcase` expands to all 40 MD3 HTML families with live Density (`0..-3`) and Motion (`Expressive`/`Standard`) switchers, backed by headless Chromium E2E tests verifying keyboard roving tabindex, 500ms typeahead, viewport edge flip, focus restoration, and strict CSP.
- `examples/desktop` adopts `weave_surface::desktop` to exercise Compact density, anchored menus, `SegmentedControl`, and `BannerView`; `hangar` validates the desktop track in production (see Hangar's `docs/md3-adoption.md`).
- CI must check all relevant feature combinations (`--features html`, `--features ssr`, `--no-default-features --features desktop`) and enforce `weave/ddd.toml` (`< 400` lines/file) and `clippy::mod_module_files = "deny"`.

## Stitch design references

- [Weave Design](https://stitch.withgoogle.com/projects/7181128358703087547) (`projects/7181128358703087547`): full 40-family HTML + UX states kit and Dual-Track Showcase (Web Console + Desktop Compact App).
- [Surface Design](https://stitch.withgoogle.com/projects/6811023535439388917) (`projects/6811023535439388917`): MD3 Expressive UX & Density (`0..-3`) matrix and 40-family Canvas parity.
- [Hangar Design](https://stitch.withgoogle.com/projects/1243902359836146073) (`projects/1243902359836146073`): Desktop Compact Settings Segmented Controls, Context/Sort Menus, and Auto-Ask Banner.
