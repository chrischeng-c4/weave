# Weave documentation

- [architecture.md](architecture.md): the crates, the layout of an app and the path of one request.
- [roadmap.md](roadmap.md): the order and the scope of the versions from the MVP to 1.0.
- [glossary.md](glossary.md): the words this project uses.
- [adr/](adr/): the design decisions and the reasons for them:
  - [ADR 0001](adr/0001-ssr-islands.md): Server rendering with islands
  - [ADR 0002](adr/0002-dev-reload.md): Reload in `weave dev`
  - [ADR 0003](adr/0003-firebase-crate.md): Firebase in its own crate
  - [ADR 0004](adr/0004-seo.md): SEO support
  - [ADR 0005](adr/0005-security-headers.md): Security headers, content security policy and a time limit
  - [ADR 0006](adr/0006-forms-and-origin-check.md): Form actions and a check of the origin
  - [ADR 0007](adr/0007-island-mount-hook.md): A DOM node hook, cleanups and unmount for islands
  - [ADR 0008](adr/0008-desktop-bridge.md): A desktop bridge from Weave state to Surface views
  - [ADR 0009](adr/0009-browser-tests.md): Browser tests drive Chromium through the DevTools protocol
  - [ADR 0010](adr/0010-base-path.md): Subpath hosting with `base_path`
  - [ADR 0011](adr/0011-server-functions-and-progressive-forms.md): Server functions and progressive form enhancement
  - [ADR 0012](adr/0012-true-hydration-and-v04-reactivity.md): True hydration, reactive control flow, and shared island state
  - [ADR 0013](adr/0013-weave-surface-bridge.md): Material 3 HTML bridge (`weave-surface`)
  - [ADR 0014](adr/0014-weave-surface-dual-track-md3.md): Dual-track Material Design 3 bridge (`weave-surface` HTML + Desktop)
  - [ADR 0015](adr/0015-firebase-auth.md): Firebase Auth ID tokens on the server
  - [ADR 0016](adr/0016-file-uploads.md): File uploads in form actions
  - [ADR 0019](adr/0019-server-sent-events.md): Server-sent events in islands
  - [ADR 0020](adr/0020-sessions-and-signed-cookies.md): Signed cookies and sessions
  - [ADR 0025](adr/0025-web-app-manifest.md): Web manifest, icons and head elements of an app on the home screen
  - [ADR 0026](adr/0026-new-version-signal.md): A signal for a new version of the app
  - [ADR 0027](adr/0027-lighthouse-check.md): A Lighthouse check of the example pages
  - [ADR 0028](adr/0028-loading-and-timers.md): Data loading and timers in islands
  - [ADR 0029](adr/0029-browser-qualification.md): Browser tests in Firefox and Safari, and the check on phones
  - [ADR 0030](adr/0030-files-over-http.md): Files over HTTP in islands
  - [ADR 0031](adr/0031-soft-navigation.md): Soft navigation for links (accepted and built; the checks by hand are not done yet)
  - [ADR 0032](adr/0032-signals-in-surface-components.md): Signals in Surface components
  - [ADR 0033](adr/0033-locales.md): One locale for the server and the islands (accepted, not built)
  - [ADR 0034](adr/0034-browser-limit-and-cleanup.md): A limit on the browsers of the tests, and their end
  - [ADR 0035](adr/0035-wasm-size-and-splitting.md): The size of the WebAssembly file, and when to split it (accepted)
  - [ADR 0036](adr/0036-compress-static-files-once.md): A static file is compressed one time (accepted)
  - [ADR 0037](adr/0037-small-backend.md): A small backend, for the web (built) and for desktop apps (accepted, not built)
  - [ADR 0038](adr/0038-refused-request-bodies.md): The rest of a body that is too large (accepted)
  - [ADR 0039](adr/0039-brotli-files-at-build.md): `weave build --release` writes Brotli 11 files for the browser package (accepted)
  - [ADR 0040](adr/0040-layout-request.md): A layout can take the request (accepted)
- [domain/](domain/): the rules of each part of the framework.
- [operations/](operations/): how to build and run an app.
  [The cost of a page on the server](operations/render-cost.md) has the benchmark.
  [Keep the browser file small](operations/small-browser-file.md) also tells how to
  run two apps on one host.
  [The cost of one change in a desktop app](operations/desktop-cost.md) has its benchmark.
  [A small backend](operations/small-backend.md) says when `App::api` fits, and when an app needs a backend of its own.
  [Checks of soft navigation by hand](operations/soft-navigation-checks.md) has the steps for Safari and a screen reader.
  - [Static file cost](operations/static-cost.md): How to measure the cost of a compressed static file.
