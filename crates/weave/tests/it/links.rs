//! The script for links on a page with `<main data-weave-shell>` (ADR 0031,
//! decisions 4 and 23). What the script does is in the browser tests of the
//! `events` example.

use axum::http::header::CONTENT_SECURITY_POLICY;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};
use weave::{App, Csp, PageRequest, Security, View, view};

use super::frame::links_script;
use super::send;

/// The limit of ADR 0031.
const LIMIT: usize = 9728;

const FORM_SCRIPT_START: &str = "<script>(()=>{if(window.__weaveForms)return;";

fn page(marked: bool, form: bool) -> View {
    let form = form.then(|| view! { <form method="post"><button>"Go"</button></form> });
    let name = if marked { "console" } else { "" };
    let main = weave::el("main")
        .child(view! { <h1>"Home"</h1> })
        .child(form);
    let main = if marked {
        main.attr("data-weave-shell", name)
    } else {
        main
    };
    view! {
        <html><head><title>"Site"</title></head><body>{main}</body></html>
    }
}

fn app(marked: bool, form: bool) -> App {
    App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", move |_: PageRequest| async move { page(marked, form) })
}

fn with_islands(app: App) -> App {
    app.package("hello").with_islands()
}

/// The HTML and the policy.
async fn load(app: App) -> (String, String) {
    let (_, headers, body) = send(app, "/").await;
    let policy = headers
        .get(CONTENT_SECURITY_POLICY)
        .and_then(|value| value.to_str().ok())
        .expect("a policy")
        .to_owned();
    (body, policy)
}

/// The text between the tags.
fn text_of(script: &str) -> &str {
    let start = script.find('>').expect("the end of the tag") + 1;
    &script[start..script.len() - "</script>".len()]
}

fn hash(text: &str) -> String {
    format!("'sha256-{}'", STANDARD.encode(Sha256::digest(text)))
}

#[tokio::test]
async fn a_marked_page_has_the_script_for_links_and_the_policy_has_its_hash() {
    let (html, policy) = load(app(true, false)).await;
    let script = links_script(&html).expect("the script");
    assert!(script.starts_with("<script>"), "{script}");
    assert!(policy.contains(&hash(text_of(&script))), "{policy}");
    assert!(!policy.contains("wasm"), "{policy}");
    assert_eq!(html.matches("<script").count(), 1, "{html}");
}

#[tokio::test]
async fn the_script_is_in_the_place_of_the_form_script() {
    let (html, _) = load(app(true, true)).await;
    assert_eq!(html.matches("<script").count(), 1, "{html}");
    let (other, _) = load(app(true, false)).await;
    assert_eq!(links_script(&html), links_script(&other));

    // A page without the attribute keeps the form script.
    let (plain, _) = load(app(false, true)).await;
    assert!(plain.contains(FORM_SCRIPT_START), "{plain}");
    assert_eq!(links_script(&plain), None);
}

#[tokio::test]
async fn without_the_enhanced_forms_the_script_has_only_the_links() {
    let (with_forms, _) = load(app(true, true)).await;
    let (alone, policy) = load(app(true, true).enhance_forms(false)).await;
    let with_forms = links_script(&with_forms).expect("the script");
    let alone = links_script(&alone).expect("the script");
    assert!(alone.len() < with_forms.len());
    assert!(!alone.contains("FormData"), "{alone}");
    assert!(with_forms.contains("FormData"), "{with_forms}");
    assert!(policy.contains(&hash(text_of(&alone))), "{policy}");
}

#[tokio::test]
async fn the_script_for_links_stays_small() {
    for enhance in [true, false] {
        let (html, _) = load(app(true, true).enhance_forms(enhance)).await;
        let script = links_script(&html).expect("the script");
        let size = text_of(&script).len();
        assert!(size <= LIMIT, "{size} bytes, forms: {enhance}");
    }
}

/// A click can bring the first island, so the script gets the loader.
#[tokio::test]
async fn in_an_app_with_islands_the_script_has_the_loader_and_the_policy_allows_it() {
    for enhance in [true, false] {
        let app = with_islands(app(true, false)).enhance_forms(enhance);
        let (html, policy) = load(app).await;
        let script = links_script(&html).expect("the script");
        let start = "<script data-weave-loader=\"import init from &quot;/_weave/hello.js&quot;;";
        assert!(script.starts_with(start), "{script}");
        let loader = script[start.find('=').unwrap() + 2..script.find("\">").unwrap()]
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        assert!(policy.contains(&hash(&loader)), "{policy}");
        assert!(policy.contains("'wasm-unsafe-eval'"), "{policy}");
        // The page has no island, so it does not load the package.
        assert!(!html.contains("<script type=\"module\""), "{html}");
    }
}

#[tokio::test]
async fn a_marked_page_without_a_frame_has_the_script_too() {
    let app = App::new().route("/", |_: PageRequest| async {
        view! {
            <html><head></head><body>
                <main data-weave-shell="login"><style>"main{margin:0}"</style></main>
            </body></html>
        }
    });
    let (_, _, html) = send(app, "/").await;
    assert!(!html.contains("data-weave-frame=\""), "{html}");
    assert!(links_script(&html).is_some(), "{html}");
}

/// Firefox has `ariaBusy` and `ariaCurrent` only from version 119.
#[tokio::test]
async fn the_script_for_links_sets_attributes_and_not_properties() {
    for enhance in [true, false] {
        let (html, _) = load(app(true, true).enhance_forms(enhance)).await;
        let script = links_script(&html).expect("the script");
        assert!(!script.contains(".aria"), "a property of ARIA");
    }
}
