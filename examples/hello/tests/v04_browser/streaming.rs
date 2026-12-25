//! Streaming SSR with `<Suspense>`: the frame first, then the parts, islands
//! and enhanced forms, without a violation of the policy (ADR 0018).

use std::sync::Arc;

use hello::islands::swap::{SwapProbe, SwapProbeProps};
use hello::islands::v04_lab::{HydrateLab, HydrateLabProps};
use weave::{App, Csp, PageResult, Security, Suspense, SuspenseProps, View, view};
use weave_browser_test::Page;

use super::{WasmGate, hello_pkg_dir, start, wait_hydrated};

fn app(csp: Csp) -> App {
    App::new()
        .package("hello")
        .with_islands()
        .package_dir(hello_pkg_dir())
        .security(Security::new().csp(csp))
}

fn document(body: View) -> View {
    view! {
        <html><head><meta charset="utf-8"/><title>"Stream"</title></head><body>
            <main>{body}</main>
        </body></html>
    }
}

/// The content of a boundary: `content` when the gate is open.
fn held(
    gate: &Arc<WasmGate>,
    content: View,
) -> impl Future<Output = View> + Send + 'static + use<> {
    let gate = Arc::clone(gate);
    async move {
        gate.wait().await;
        content
    }
}

fn mounts(count: u32) -> String {
    format!("document.documentElement.getAttribute('data-swap-mounts') === '{count}'")
}

const COMPLETE: &str = "document.readyState === 'complete'";

/// Starts a page whose answer is not complete, so `Page::goto` would wait.
async fn open(app: App, hold_wasm: bool) -> (weave_browser_test::TestServer, Page, Arc<WasmGate>) {
    // `/idle` loads at once. Then the test starts the slow page itself.
    let app = app.route("/idle", |_| async { document(View::Empty) });
    let (server, page, wasm) = start(app, "/idle", hold_wasm).await;
    page.eval("location.assign('/stream')").await;
    (server, page, wasm)
}

async fn clean(page: &Page) {
    page.ensure(
        page.violations().is_empty(),
        &format!("no violation: {:?}", page.violations()),
    )
    .await;
    // Chromium also logs the status 422 of an answer to a form.
    let mut console = page.console();
    console.retain(|line| !line.contains("status of 422"));
    page.ensure(
        console.is_empty(),
        &format!("no console message: {console:?}"),
    )
    .await;
}

/// The boundary is where the content is, and it has the layout of its place.
const NO_PARTS: &str = "document.querySelector('weave-part, weave-suspense[data-weave-id], [aria-busy]') === null \
     && [...document.querySelectorAll('weave-suspense')]\
        .every(e => getComputedStyle(e).display === 'contents')";

async fn islands_before_and_after_the_part(csp: Csp) {
    let gate = WasmGate::new(false);
    let part = Arc::clone(&gate);
    let app = app(csp).route("/stream", move |_| {
        let content = held(&part, view! { <SwapProbe/> });
        async move {
            document(view! {
                <h1>"Frame"</h1>
                <HydrateLab/>
                <Suspense fallback={view! { <p id="wait">"Loading"</p> }} content={content}/>
            })
        }
    });
    let (_server, page, _wasm) = open(app, false).await;
    wait_hydrated(&page).await;
    page.expect(
        "the fallback, and no end of the document",
        "document.getElementById('wait') !== null && document.readyState === 'loading'",
    )
    .await;
    // The island of the first part works before the last part is here.
    page.eval("document.getElementById('hydrate-bump').click()")
        .await;
    page.wait_for(
        "the island reacts",
        "document.getElementById('hydrate-bump').textContent === 'Count: 1'",
    )
    .await;
    gate.release();
    page.wait_for("the island of the part", &mounts(1)).await;
    page.wait_for("the whole document", COMPLETE).await;
    page.expect(
        "one mount",
        &format!(
            "{} && !document.documentElement.hasAttribute('data-swap-cleanups')",
            mounts(1)
        ),
    )
    .await;
    page.expect(
        "the parts are in place",
        &format!("{NO_PARTS} && document.getElementById('wait') === null"),
    )
    .await;
    page.click("#swap-count").await;
    page.wait_for(
        "the island of the part reacts",
        "document.getElementById('swap-count').textContent === 'Count: 1'",
    )
    .await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn streamed_islands_work_under_the_policy() {
    islands_before_and_after_the_part(Csp::new()).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn streamed_islands_work_with_strict_style_attributes() {
    islands_before_and_after_the_part(Csp::new().strict_style_attributes()).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_late_part_brings_the_first_island() {
    let gate = WasmGate::new(false);
    let part = Arc::clone(&gate);
    let app = app(Csp::new()).route("/stream", move |_| {
        let content = held(&part, view! { <SwapProbe/> });
        async move {
            document(
                view! { <p id="frame">"…"</p><Suspense fallback="Loading" content={content}/> },
            )
        }
    });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for("the frame", "document.getElementById('frame') !== null")
        .await;
    page.expect(
        "no script of an island yet",
        "document.querySelector('script[type=module]') === null",
    )
    .await;
    gate.release();
    page.wait_for("the island", &mounts(1)).await;
    page.wait_for("the whole document", COMPLETE).await;
    page.expect(
        "one loader and one mount",
        &format!(
            "document.querySelectorAll('script[type=module]').length === 1 && {}",
            mounts(1)
        ),
    )
    .await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_of_a_fallback_is_unmounted() {
    let gate = WasmGate::new(false);
    let part = Arc::clone(&gate);
    let app = app(Csp::new()).route("/stream", move |_| {
        let content = held(&part, view! { <p id="done">"done"</p> });
        async move {
            document(view! { <Suspense fallback={view! { <SwapProbe/> }} content={content}/> })
        }
    });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for("the island of the fallback", &mounts(1))
        .await;
    gate.release();
    page.wait_for(
        "it is unmounted",
        "document.documentElement.getAttribute('data-swap-cleanups') === '1' \
         && document.getElementById('done') !== null",
    )
    .await;
    page.expect("no second mount", &mounts(1)).await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn wasm_that_starts_after_the_move_mounts_one_time() {
    let gate = WasmGate::new(true);
    let part = Arc::clone(&gate);
    let app =
        app(Csp::new()).route("/stream", move |_| {
            let content = held(&part, view! { <SwapProbe/> });
            async move {
                document(view! { <HydrateLab/><Suspense fallback="Loading" content={content}/> })
            }
        });
    let (_server, page, wasm) = open(app, true).await;
    page.wait_for(
        "the part is in place before the WebAssembly",
        &format!("document.querySelector('weave-suspense #swap-count') !== null && {NO_PARTS}"),
    )
    .await;
    wasm.release();
    wait_hydrated(&page).await;
    page.wait_for("the island of the part", &mounts(1)).await;
    page.click("#swap-count").await;
    page.wait_for(
        "one click counts one time",
        "document.getElementById('swap-count').textContent === 'Count: 1'",
    )
    .await;
    page.expect("one mount", &mounts(1)).await;
    clean(&page).await;
}

/// The WebAssembly can start when a part is parsed and not moved yet.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_inside_a_part_that_waits_is_not_mounted() {
    let app = app(Csp::new()).route("/stream", |_| async {
        document(view! {
            <weave-part hidden><SwapProbe/></weave-part>
            <HydrateLab/>
        })
    });
    let (server, page, _wasm) = open(app, false).await;
    let _ = &server;
    wait_hydrated(&page).await;
    page.expect(
        "not mounted",
        "!document.documentElement.hasAttribute('data-swap-mounts')",
    )
    .await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_content_is_there_without_javascript() {
    let app = app(Csp::new()).route("/stream", |_| async {
        document(view! {
            <Suspense fallback="FALLBACK" content={async {
                tokio::task::yield_now().await;
                view! {
                    <p>"OUTER"</p>
                    <Suspense fallback="INNERFALLBACK" content={async {
                        tokio::task::yield_now().await;
                        "INNER"
                    }}/>
                }
            }}/>
        })
    });
    let (server, page, _wasm) = start(app, "/stream", false).await;
    page.disable_javascript().await;
    page.goto(&server.url("/stream")).await;
    page.expect(
        "the content and no fallback",
        "document.body.innerText.includes('OUTER') && document.body.innerText.includes('INNER') \
         && !document.body.innerText.includes('FALLBACK')",
    )
    .await;
    clean(&page).await;
}

fn form() -> View {
    view! {
        <form method="post">
            <button id="send" name="to" value="view">"Send"</button>
            <button id="go" name="to" value="redirect">"Go"</button>
        </form>
    }
}

/// The answers to the forms stream too.
async fn forms_while_the_page_streams(own_main: bool, csp: Csp) {
    let gate = WasmGate::new(false);
    let part = Arc::clone(&gate);
    let wrap = move |body: View| {
        if own_main {
            document(body)
        } else {
            view! { <html><head><title>"Stream"</title></head><body>{body}</body></html> }
        }
    };
    let app = app(csp)
        .route("/stream", move |_| {
            let content = held(&part, view! { <p id="old">"old"</p> });
            async move { wrap(view! { {form()}<Suspense fallback="Loading" content={content}/> }) }
        })
        .action("/stream", move |request| async move {
            if request.form("to") == Some("redirect") {
                return PageResult::Redirect("/next".to_owned());
            }
            PageResult::from(wrap(view! {
                {form()}
                <Suspense fallback="Loading" content={async {
                    tokio::task::yield_now().await;
                    view! { <p id="answered">"answered"</p><SwapProbe/> }
                }}/>
            }))
            .status(422)
        })
        .route("/next", move |_| async move {
            wrap(view! {
                <Suspense fallback="Loading" content={async {
                    tokio::task::yield_now().await;
                    view! { <p id="next">"next"</p> }
                }}/>
            })
        });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for("the form", "document.getElementById('send') !== null")
        .await;
    page.mark_window().await;
    page.eval("document.getElementById('send').click()").await;
    page.wait_for(
        "the answer with its part",
        &format!(
            "document.getElementById('answered') !== null && {} && {NO_PARTS}",
            mounts(1)
        ),
    )
    .await;
    // Now the part of the first answer arrives. It has no place.
    gate.release();
    page.wait_for("the whole first answer", COMPLETE).await;
    page.expect(
        "the old part is gone",
        &format!(
            "document.getElementById('old') === null && {NO_PARTS} && {}",
            mounts(1)
        ),
    )
    .await;
    page.eval("document.getElementById('swap-count').click()")
        .await;
    page.wait_for(
        "the island of the answer reacts",
        "document.getElementById('swap-count').textContent === 'Count: 1'",
    )
    .await;
    page.eval("document.getElementById('go').click()").await;
    page.wait_for(
        "the page after the redirect",
        &format!("document.getElementById('next') !== null && location.pathname === '/next' && {NO_PARTS}"),
    )
    .await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forms_swap_main_while_the_page_streams() {
    forms_while_the_page_streams(true, Csp::new()).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forms_swap_the_body_while_the_page_streams() {
    forms_while_the_page_streams(false, Csp::new().strict_style_attributes()).await;
}

const ONE_LOADER: &str = "document.querySelectorAll('script[type=module]').length === 1";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn many_late_islands_load_the_webassembly_one_time() {
    let (first, second) = (WasmGate::new(false), WasmGate::new(false));
    let gates = (Arc::clone(&first), Arc::clone(&second));
    let app = app(Csp::new()).route("/stream", move |_| {
        let one = held(&gates.0, view! { <SwapProbe/> });
        let two = held(&gates.1, view! { <SwapProbe/> });
        async move {
            document(view! {
                <Suspense fallback="1" content={one}/>
                <Suspense fallback="2" content={two}/>
            })
        }
    });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for(
        "the frame",
        "document.querySelector('weave-suspense') !== null",
    )
    .await;
    page.eval(
        "window.__moves = []; document.addEventListener('weave:before-swap', \
         e => window.__moves.push(e.target.localName))",
    )
    .await;
    first.release();
    page.wait_for("the first island", &mounts(1)).await;
    second.release();
    page.wait_for("the second island", &mounts(2)).await;
    page.wait_for("the whole document", COMPLETE).await;
    page.expect("one loader", &format!("{ONE_LOADER} && {}", mounts(2)))
        .await;
    page.expect(
        "each move says so on the part and on the boundary",
        "window.__moves.join() === 'weave-part,weave-suspense,weave-part,weave-suspense'",
    )
    .await;
    clean(&page).await;
}

/// The answer to a form brings the first island while a part outside `<main>`
/// still waits, and that part has an island too.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_answer_and_a_late_part_load_the_webassembly_one_time() {
    let gate = WasmGate::new(false);
    let part = Arc::clone(&gate);
    let app = app(Csp::new())
        .route("/stream", move |_| {
            let content = held(&part, view! { <SwapProbe/> });
            async move {
                view! {
                    <html><head><title>"Stream"</title></head><body>
                        <main>{form()}</main>
                        <aside><Suspense fallback="Loading" content={content}/></aside>
                    </body></html>
                }
            }
        })
        .action("/stream", |_| async {
            PageResult::from(document(view! { <SwapProbe/> })).status(422)
        });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for(
        "the form",
        "document.querySelector('aside weave-suspense') !== null",
    )
    .await;
    page.eval("document.getElementById('send').click()").await;
    page.wait_for("the island of the answer", &mounts(1)).await;
    gate.release();
    page.wait_for("the island of the part", &mounts(2)).await;
    page.wait_for("the whole document", COMPLETE).await;
    page.expect("one loader", &format!("{ONE_LOADER} && {}", mounts(2)))
        .await;
    clean(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_answer_does_not_load_the_webassembly_again() {
    let app = app(Csp::new())
        .route("/stream", |_| async {
            document(view! {
                {form()}
                <SwapProbe/>
                <Suspense fallback="Loading" content={async {
                    tokio::task::yield_now().await;
                    "part"
                }}/>
            })
        })
        .action("/stream", |_| async {
            PageResult::from(document(
                view! { <p id="answered">"answered"</p><SwapProbe/> },
            ))
            .status(422)
        });
    let (_server, page, _wasm) = open(app, false).await;
    page.wait_for("the island", &mounts(1)).await;
    page.wait_for("the whole document", COMPLETE).await;
    page.click("#send").await;
    page.wait_for("the island of the answer", &mounts(2)).await;
    page.expect("one loader", &format!("{ONE_LOADER} && {}", mounts(2)))
        .await;
    clean(&page).await;
}

/// Boundaries that are ready, late, nested and failed.
fn four_kinds() -> View {
    view! {
        <Suspense fallback="…" content={async { view! { <p id="ready">"ready"</p> } }}/>
        <Suspense fallback="…" content={async {
            tokio::task::yield_now().await;
            view! {
                <p id="late">"late"</p>
                <Suspense fallback="…" content={async {
                    tokio::task::yield_now().await;
                    view! { <p id="nested">"nested"</p> }
                }}/>
            }
        }}/>
        <Suspense fallback="…" content={async {
            tokio::task::yield_now().await;
            Err::<View, _>("no data")
        }} error={view! { <p id="failed">"failed"</p> }}/>
    }
}

const FOUR: &str = "['ready', 'late', 'nested', 'failed'].every(id => \
     document.querySelector(`main weave-suspense #${id}`) !== null)";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn every_kind_of_boundary_arrives_in_a_page_and_in_a_form_answer() {
    // The first page has no boundary, so it has no rule for them: the form
    // script gives the ones of the answer their layout.
    let app = app(Csp::new().strict_style_attributes())
        .route("/stream", |_| async { document(form()) })
        .action("/stream", |_| async {
            PageResult::from(document(view! { {form()} {four_kinds()} })).status(422)
        })
        .route("/kinds", |_| async { document(four_kinds()) });
    let (server, page, _wasm) = start(app, "/stream", false).await;
    page.click("#send").await;
    page.wait_for(
        "the boundaries of the answer",
        &format!("{FOUR} && {NO_PARTS}"),
    )
    .await;
    page.expect(
        "the boundaries of the answer have no box",
        "[...document.querySelectorAll('main weave-suspense')]\
         .every(e => getComputedStyle(e).display === 'contents')",
    )
    .await;
    clean(&page).await;
    page.goto(&server.url("/kinds")).await;
    page.expect("the boundaries of a page", &format!("{FOUR} && {NO_PARTS}"))
        .await;
    clean(&page).await;
}
