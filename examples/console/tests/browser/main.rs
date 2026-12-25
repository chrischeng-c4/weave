//! The example in a headless Chromium or Firefox: at the root, and below a
//! base path.
//!
//! Run with:
//! `CARGO_TARGET_DIR=/tmp/cargo-target/weave cargo test -p console -- --include-ignored`

#[path = "../../../events/tests/common/pkg.rs"]
mod pkg;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use tower::ServiceExt as _;
use weave::{Sessions, SigningKey};
use weave_browser_test::{Page, PostRule, TestServer};

/// How the app is below a path.
#[derive(Clone, Copy, PartialEq)]
enum Base {
    Root,
    /// `App::base_path_nested`.
    Nested,
    /// `App::base_path`, behind a proxy that takes the prefix away.
    Stripped,
}

impl Base {
    fn prefix(self) -> &'static str {
        match self {
            Base::Root => "",
            Base::Nested | Base::Stripped => "/team",
        }
    }
}

/// A proxy that serves `app` below `/team` and takes that prefix away.
fn behind_proxy(app: Router) -> Router {
    Router::new().fallback(move |mut request: Request| {
        let app = app.clone();
        async move {
            let address = request.uri().path_and_query().map(ToString::to_string);
            let rest = address.as_deref().and_then(|all| all.strip_prefix("/team"));
            let Some(rest) = rest else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let rest = format!("/{}", rest.trim_start_matches('/'));
            *request.uri_mut() = rest.parse().expect("an address");
            let Ok(response) = app.oneshot(request).await;
            response
        }
    })
}

struct Run {
    server: TestServer,
    page: Page,
    base: Base,
    /// The requests for the event stream that the server got.
    feeds: Arc<AtomicUsize>,
}

async fn serve(base: Base) -> Run {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    let folder = PKG.get_or_init(|| pkg::build("console")).clone();
    let key = SigningKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
    let sessions = Sessions::new(key.expect("a key")).not_secure();
    let app = console::server::server(sessions)
        .package_dir(folder)
        .public_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/public"));
    let router = match base {
        Base::Root => app.into_router(),
        Base::Nested => app.base_path_nested("/team").into_router(),
        Base::Stripped => behind_proxy(app.base_path("/team").into_router()),
    };
    let feeds = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&feeds);
    let router = router.layer(middleware::from_fn(move |request: Request, next: Next| {
        if request.uri().path().ends_with("/feed") {
            count.fetch_add(1, Ordering::SeqCst);
        }
        next.run(request)
    }));
    Run {
        server: TestServer::start(router).await,
        page: Page::open().await,
        base,
        feeds,
    }
}

impl Run {
    /// The path as the browser shows it.
    fn path(&self, path: &str) -> String {
        format!("{}{path}", self.base.prefix())
    }

    fn url(&self, path: &str) -> String {
        self.server.url(&self.path(path))
    }

    fn feeds(&self) -> usize {
        self.feeds.load(Ordering::SeqCst)
    }

    /// Waits for the address and the `<h1>` of a page.
    async fn shows(&self, path: &str, heading: &str) {
        self.page
            .wait_for(
                &format!("the page {heading} at {path}"),
                &format!(
                    "document.readyState !== 'loading' && location.pathname === '{}' \
                     && document.querySelector('main h1')?.textContent === '{heading}'",
                    self.path(path)
                ),
            )
            .await;
    }

    /// Fills the sign-in form that the page shows.
    async fn sign_in(&self, user: &str) {
        self.shows("/login", "Sign in").await;
        self.page.type_into("input[name=user]", user).await;
        self.page.type_into("input[name=password]", "demo").await;
        self.page.click("#sign-in").await;
        self.shows("/", "Overview").await;
    }

    /// Opens the app and signs in, with JavaScript on.
    async fn open(base: Base, user: &str) -> Run {
        let run = serve(base).await;
        run.page.goto(&run.url("/")).await;
        run.sign_in(user).await;
        live(&run.page, user).await;
        run
    }
}

/// Waits for an event of this user. The island has then started.
async fn live(page: &Page, user: &str) {
    page.wait_for(
        &format!("an event for {user}"),
        &format!("document.getElementById('feed')?.textContent.includes('{user}: update')"),
    )
    .await;
}

/// The number of the last event.
async fn update(page: &Page) -> u64 {
    page.eval("Number(document.getElementById('feed').textContent.split('update ')[1])")
        .await
        .as_u64()
        .expect("a number")
}

/// The menu marks this page and no other.
async fn marked(page: &Page, name: &str) {
    page.wait_for(
        &format!("{name} as the current page"),
        &format!(
            "[...document.querySelectorAll('nav [aria-current=\"page\"]')]\
             .map(link => link.textContent).join() === '{name}'"
        ),
    )
    .await;
    page.wait_for(
        &format!("the title of {name}"),
        &format!("document.title === '{name} - Console'"),
    )
    .await;
}

/// Nothing of this user is in what the page shows. The sign-in page names both
/// accounts in its hint, so this looks for what belongs to a user. `when` says
/// which step this is, for the message of a failure.
async fn no_trace(page: &Page, user: &str, when: &str) {
    let found = page
        .eval(&format!(
            "(() => {{ const shown = document.body?.innerText ?? ''; \
             const typed = [...document.querySelectorAll('input')].map(input => input.value); \
             return ['Signed in as {user}', '{user}: update', 'Report of {user}', 'tangerine']\
             .filter(text => shown.includes(text)) \
             .concat(typed.filter(value => value === '{user}' || value.includes('tangerine'))) \
             .join(', '); }})()"
        ))
        .await;
    page.ensure(
        found == "",
        &format!("nothing of {user} {when}, but there is: {found}"),
    )
    .await;
}

/// The page has no shell of the console.
async fn no_shell(page: &Page) {
    page.expect(
        "no menu, no feed and no button to sign out",
        "!document.querySelector('nav, #feed, #sign-out')",
    )
    .await;
}

/// Goes one entry back. It fails when the browser stays where it was.
async fn back(page: &Page) {
    static STEPS: AtomicUsize = AtomicUsize::new(0);
    // A document that Back shows again keeps its marks, so each call has a
    // value of its own.
    let step = STEPS.fetch_add(1, Ordering::SeqCst);
    page.eval(&format!("window.weaveStep = {step}")).await;
    let before = page.eval("location.href").await;
    page.eval("history.back()").await;
    page.wait_for(
        "Back to leave the page",
        &format!(
            "(window.weaveStep !== {step} || location.href !== {before}) \
             && document.readyState === 'complete' \
             && !document.querySelector('main[aria-busy]')"
        ),
    )
    .await;
    // A request that Back started can still be on its way.
    tokio::time::sleep(Duration::from_millis(300)).await;
}

const REPORTS: &str = "nav li:nth-child(2) a";
const SETTINGS: &str = "nav li:nth-child(3) a";
const OVERVIEW: &str = "nav li:nth-child(1) a";

async fn the_shell_stays(base: Base) {
    let run = Run::open(base, "ada").await;
    let page = &run.page;
    page.click("#help summary").await;
    page.eval("window.kept = document.getElementById('feed')")
        .await;
    page.mark_window().await;
    let first = update(page).await;
    marked(page, "Overview").await;

    page.click(REPORTS).await;
    page.wait_for("the fallback", "!!document.getElementById('loading')")
        .await;
    run.shows("/reports", "Reports").await;
    marked(page, "Reports").await;
    page.wait_for(
        "the report",
        "document.getElementById('report')?.textContent.includes('Report of ada') \
         && !document.getElementById('loading')",
    )
    .await;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    marked(page, "Settings").await;
    page.click(OVERVIEW).await;
    run.shows("/", "Overview").await;
    marked(page, "Overview").await;

    back(page).await;
    run.shows("/settings", "Settings").await;
    marked(page, "Settings").await;
    back(page).await;
    run.shows("/reports", "Reports").await;
    marked(page, "Reports").await;
    page.eval("setTimeout(() => history.forward(), 0)").await;
    run.shows("/settings", "Settings").await;
    marked(page, "Settings").await;

    page.ensure(page.window_is_marked().await, "no whole page load")
        .await;
    page.expect(
        "the same island",
        "window.kept === document.getElementById('feed')",
    )
    .await;
    page.expect(
        "the help stays open",
        "document.getElementById('help').open",
    )
    .await;
    page.wait_for(
        "more events",
        &format!("Number(window.kept.textContent.split('update ')[1]) > {first}"),
    )
    .await;
    page.ensure(run.feeds() == 1, &format!("one stream: {}", run.feeds()))
        .await;
    page.ensure(page.violations().is_empty(), "no violation of the policy")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_shell_and_its_stream_stay_between_the_three_pages() {
    the_shell_stays(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_shell_stays_below_a_nested_base_path() {
    the_shell_stays(Base::Nested).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_shell_stays_behind_a_proxy_that_strips_the_base_path() {
    the_shell_stays(Base::Stripped).await;
}

async fn the_form_keeps_the_shell(base: Base) {
    let run = Run::open(base, "ada").await;
    let page = &run.page;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    page.mark_window().await;

    page.click("#save").await;
    page.wait_for(
        "the error, with the focus on the field",
        "!!document.getElementById('note-error') \
         && document.activeElement?.getAttribute('aria-invalid') === 'true'",
    )
    .await;
    page.type_into("input[name=note]", "tangerine").await;
    page.click("#save").await;
    page.wait_for(
        "the saved note",
        "document.getElementById('saved')?.textContent === 'tangerine'",
    )
    .await;
    run.shows("/settings", "Settings").await;
    marked(page, "Settings").await;
    page.ensure(page.window_is_marked().await, "no whole page load")
        .await;
    page.ensure(run.feeds() == 1, &format!("one stream: {}", run.feeds()))
        .await;
    page.ensure(page.violations().is_empty(), "no violation of the policy")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_in_the_console_keeps_the_shell() {
    the_form_keeps_the_shell(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_keeps_the_shell_below_a_base_path() {
    the_form_keeps_the_shell(Base::Stripped).await;
}

/// Signed in as `ada`, with a saved note, a note that is typed and not saved,
/// and then signed out.
async fn ada_signs_out(base: Base) -> Run {
    let run = Run::open(base, "ada").await;
    let page = &run.page;
    page.click(REPORTS).await;
    run.shows("/reports", "Reports").await;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    page.type_into("input[name=note]", "tangerine").await;
    page.click("#save").await;
    page.wait_for("the saved note", "!!document.getElementById('saved')")
        .await;
    page.type_into("input[name=note]", "tangerine, not saved")
        .await;
    page.mark_window().await;

    page.click("#sign-out").await;
    run.shows("/login", "Sign in").await;
    page.ensure(!page.window_is_marked().await, "a whole page load")
        .await;
    no_shell(page).await;
    no_trace(page, "ada", "after the sign-out").await;
    run
}

async fn signing_out_leaves_nothing(base: Base) {
    let run = ada_signs_out(base).await;
    let page = &run.page;
    // The settings, the reports, the overview and the first sign-in page.
    for step in 1..=4 {
        back(page).await;
        no_shell(page).await;
        no_trace(page, "ada", &format!("after Back number {step}")).await;
    }
}

async fn the_next_user_sees_nothing(base: Base) {
    let run = ada_signs_out(base).await;
    let page = &run.page;
    run.sign_in("ben").await;
    live(page, "ben").await;
    no_trace(page, "ada", "when ben is signed in").await;
    // Each entry of `ada`, down to the first sign-in page.
    for step in 1..=5 {
        back(page).await;
        no_trace(page, "ada", &format!("after Back number {step} of ben")).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_signing_out_nothing_of_the_user_can_be_seen() {
    signing_out_leaves_nothing(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn signing_out_leaves_nothing_below_a_nested_base_path() {
    signing_out_leaves_nothing(Base::Nested).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn signing_out_leaves_nothing_behind_a_proxy() {
    signing_out_leaves_nothing(Base::Stripped).await;
}

/// Posts to the sign-in page, as a second tab of the same browser does.
async fn another_tab(run: &Run, form: &str) {
    run.page
        .eval(&format!(
            "fetch('{}', {{method: 'POST', body: new URLSearchParams('{form}')}})\
             .then(answer => answer.status)",
            run.path("/login")
        ))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_a_sign_out_in_another_tab_a_click_loads_the_sign_in_page() {
    let run = Run::open(Base::Root, "ada").await;
    let page = &run.page;
    page.mark_window().await;
    another_tab(&run, "sign-out=yes").await;
    page.click(REPORTS).await;
    run.shows("/login", "Sign in").await;
    page.ensure(!page.window_is_marked().await, "a whole page load")
        .await;
    no_shell(page).await;
    no_trace(page, "ada", "at the end").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_another_user_signs_in_in_another_tab_a_click_loads_a_new_shell() {
    let run = Run::open(Base::Root, "ada").await;
    let page = &run.page;
    page.mark_window().await;
    another_tab(&run, "user=ben&password=demo").await;
    page.click(REPORTS).await;
    run.shows("/reports", "Reports").await;
    live(page, "ben").await;
    page.wait_for(
        "the report of ben",
        "document.getElementById('report')?.textContent.includes('Report of ben')",
    )
    .await;
    page.ensure(!page.window_is_marked().await, "a whole page load")
        .await;
    no_trace(page, "ada", "at the end").await;
}

async fn works_without_javascript(base: Base) {
    let run = serve(base).await;
    let page = &run.page;
    page.disable_javascript().await;
    page.goto(&run.url("/")).await;
    run.sign_in("ada").await;
    page.click(REPORTS).await;
    run.shows("/reports", "Reports").await;
    marked(page, "Reports").await;
    // Without JavaScript a late part stays at the end of the page, and a style
    // hides the fallback (ADR 0018, decision 8).
    page.wait_for(
        "the report is shown, and the fallback is not",
        "document.body.innerText.includes('Report of ada') \
         && !document.body.innerText.includes('Loading the report')",
    )
    .await;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    page.click("#save").await;
    page.wait_for("the error", "!!document.getElementById('note-error')")
        .await;
    page.type_into("input[name=note]", "tangerine").await;
    page.click("#save").await;
    page.wait_for(
        "the saved note",
        "document.getElementById('saved')?.textContent === 'tangerine'",
    )
    .await;
    page.click(OVERVIEW).await;
    run.shows("/", "Overview").await;
    page.click("#sign-out").await;
    run.shows("/login", "Sign in").await;
    no_shell(page).await;
    no_trace(page, "ada", "at the end").await;
    for _ in 0..4 {
        back(page).await;
        no_trace(page, "ada", "at the end").await;
    }
    page.ensure(run.feeds() == 0, "no stream without JavaScript")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_works_without_javascript() {
    works_without_javascript(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_works_without_javascript_below_a_base_path() {
    works_without_javascript(Base::Nested).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_next_user_of_the_browser_sees_nothing() {
    the_next_user_sees_nothing(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_next_user_sees_nothing_below_a_base_path() {
    the_next_user_sees_nothing(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_of_a_tab_that_another_user_signed_in_to_loads_a_new_shell() {
    let run = Run::open(Base::Root, "ada").await;
    let page = &run.page;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    page.mark_window().await;
    another_tab(&run, "user=ben&password=demo").await;
    page.click("#save").await;
    live(page, "ben").await;
    run.shows("/settings", "Settings").await;
    page.ensure(!page.window_is_marked().await, "a whole page load")
        .await;
    no_trace(page, "ada", "in the shell of ben").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_sign_out_is_sent_while_a_save_is_on_its_way() {
    let run = Run::open(Base::Root, "ada").await;
    let page = &run.page;
    page.click(SETTINGS).await;
    run.shows("/settings", "Settings").await;
    page.on_path("/settings", PostRule::Hold);
    page.type_into("input[name=note]", "tea").await;
    page.click("#save").await;
    page.wait_for_posts(2).await;
    page.click("#sign-out").await;
    run.shows("/login", "Sign in").await;
    no_shell(page).await;
}
