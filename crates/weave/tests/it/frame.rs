//! The frame of a page for soft navigation (ADR 0031, decisions 5 and 6): what
//! changes it, what takes it away, and what leaves it as it is.

use std::process::Command;

use axum::http::HeaderMap;
use axum::http::header::SET_COOKIE;
use serde::{Deserialize, Serialize};
use weave::__private::island;
use weave::{
    App, Csp, Head, HeadProps, Metadata, PageRequest, PageResult, Security, Sessions, SigningKey,
    Site, StyleSheet, Suspense, SuspenseProps, Version, View, el, view,
};

use super::package::{HASH, PREVIOUS, Pkg};
use super::static_export::Temp;
use super::{fetch, send};

weave::styles!(card, "css/card.css");

type Attrs = Vec<(&'static str, &'static str)>;

/// A document. Each test changes one thing of it.
struct Doc {
    shell: Option<&'static str>,
    html: Attrs,
    body: Attrs,
    head: View,
    /// Before `<main>`.
    nav: View,
    region: View,
    /// After `<main>`.
    foot: View,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            shell: Some("console"),
            html: vec![("lang", "en")],
            body: Vec::new(),
            head: View::Empty,
            nav: view! { <a href="/">"Home"</a> },
            region: view! { <h1>"Home"</h1> },
            foot: View::Empty,
        }
    }
}

fn with(tag: &'static str, attrs: Attrs) -> weave::Element {
    attrs
        .into_iter()
        .fold(el(tag), |element, (name, value)| element.attr(name, value))
}

impl Doc {
    fn build(self) -> View {
        let main = with(
            "main",
            self.shell
                .into_iter()
                .map(|name| ("data-weave-shell", name))
                .collect(),
        );
        let head = el("head")
            .child(view! { <title>"Site"</title> })
            .child(self.head);
        let body = with("body", self.body)
            .child(el("nav").child(self.nav))
            .child(main.child(self.region))
            .child(self.foot);
        with("html", self.html).child(head).child(body).into()
    }
}

/// An app whose `/` is this document.
fn app(doc: fn() -> Doc) -> App {
    App::new().route("/", move |_: PageRequest| async move { doc().build() })
}

/// What the server wrote on the first `<main>`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Marks {
    frame: Option<String>,
    key: Option<String>,
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = format!(" {name}=\"");
    let rest = &tag[tag.find(&start)? + start.len()..];
    Some(rest[..rest.find('"')?].to_owned())
}

/// The page without the script for links, which every marked page has, or
/// without the form script, which a page without the name has when it
/// streams. The text of the first names the two attributes.
fn without_script(html: &str) -> String {
    let script = html.split_inclusive("</script>").find_map(|part| {
        let tag = &part[part.rfind("<script")?..];
        tag.contains("window.__weaveForms=1").then_some(tag)
    });
    html.replace(script.unwrap_or_default(), "")
}

/// The inline script for links, with its tag.
pub(super) fn links_script(html: &str) -> Option<String> {
    html.split_inclusive("</script>").find_map(|part| {
        let tag = &part[part.rfind("<script")?..];
        tag.contains("main[data-weave-shell-key]")
            .then(|| tag.to_owned())
    })
}

fn marks_of(html: &str) -> Marks {
    let html = &without_script(html);
    let rest = &html[html.find("<main").expect("a <main>")..];
    let tag = &rest[..rest.find('>').expect("the end of the tag")];
    let marks = Marks {
        frame: attribute(tag, "data-weave-frame"),
        key: attribute(tag, "data-weave-shell-key"),
    };
    let count = |name: &str| html.matches(name).count();
    assert_eq!(
        count("data-weave-frame"),
        usize::from(marks.frame.is_some()),
        "{html}"
    );
    assert_eq!(
        count("data-weave-shell-key"),
        usize::from(marks.key.is_some()),
        "{html}"
    );
    marks
}

async fn html(app: App) -> String {
    send(app, "/").await.2
}

/// The marks of a page that has a frame.
async fn framed(app: App) -> Marks {
    let html = html(app).await;
    let marks = marks_of(&html);
    for hash in [&marks.frame, &marks.key] {
        let hash = hash.as_deref().unwrap_or_else(|| panic!("a hash: {html}"));
        assert!(
            hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "{html}"
        );
    }
    marks
}

/// The two pages do not fit together, and the shell key is the same.
async fn only_the_frame_differs(one: App, two: App) {
    let (one, two) = (framed(one).await, framed(two).await);
    assert_ne!(one.frame, two.frame);
    assert_eq!(one.key, two.key);
}

async fn both_differ(one: App, two: App) {
    let (one, two) = (framed(one).await, framed(two).await);
    assert_ne!(one.frame, two.frame);
    assert_ne!(one.key, two.key);
}

fn strict() -> Security {
    Security::new().csp(Csp::new().strict_style_attributes())
}

/// An app with islands, as `weave-build` makes it.
fn with_islands(app: App) -> App {
    app.package("hello").with_islands()
}

/// The two pages fit together: in a plain app, with a policy and under strict
/// style attributes.
async fn nothing_differs(one: fn() -> Doc, two: fn() -> Doc) {
    let settings: [fn(App) -> App; 3] = [
        |app| app,
        |app| app.security(Security::new().csp(Csp::new())),
        |app| app.security(strict()),
    ];
    for setting in settings {
        let make = |doc| setting(with_islands(app(doc)));
        assert_eq!(framed(make(one)).await, framed(make(two)).await);
    }
}

/// The page has the key and no frame.
async fn no_frame(app: App) {
    let html = html(app).await;
    let marks = marks_of(&html);
    assert_eq!(marks.frame, None, "{html}");
    assert!(marks.key.is_some(), "{html}");
}

fn plain() -> Doc {
    Doc::default()
}

// Decision 5: the frame and the key.

#[tokio::test]
async fn the_marks_are_the_only_difference_to_a_page_without_the_name() {
    let marked = html(app(plain)).await;
    let marks = framed(app(plain)).await;
    let text = format!(
        " data-weave-shell-key=\"{}\" data-weave-frame=\"{}\"",
        marks.key.expect("a key"),
        marks.frame.expect("a frame")
    );
    let bare = html(app(|| Doc {
        shell: None,
        ..plain()
    }))
    .await;
    assert_eq!(
        without_script(&marked)
            .replace(&text, "")
            .replace(" data-weave-shell=\"console\"", ""),
        bare
    );
    assert!(marked.contains(" data-weave-shell=\"console\""), "{marked}");
}

/// The marks move what comes after them: the end of the head and of the body.
#[tokio::test]
async fn the_marks_are_the_only_difference_also_in_a_page_with_late_parts_and_styles() {
    fn full(shell: Option<&'static str>) -> Doc {
        Doc {
            shell,
            nav: badge(1),
            region: view! { <p class=card::card>"card"</p>{suspense(badge(2), true)} },
            foot: view! { <p>"foot"</p> },
            ..plain()
        }
    }
    /// The region is before the head here.
    fn turned(shell: Option<&'static str>) -> View {
        let Doc { region, .. } = full(shell);
        let main = with(
            "main",
            shell
                .into_iter()
                .map(|name| ("data-weave-shell", name))
                .collect(),
        );
        el("html")
            .child(main.child(region))
            .child(el("head"))
            .child(el("body").child("text"))
            .into()
    }
    let views: [fn(Option<&'static str>) -> View; 2] = [|shell| full(shell).build(), turned];
    for view in views {
        for security in [Security::new(), strict()] {
            for streaming in [true, false] {
                let page = |shell| {
                    let app =
                        App::new().route("/", move |_: PageRequest| async move { view(shell) });
                    with_islands(app)
                        .security(security.clone())
                        .streaming(streaming)
                };
                let marked = without_script(&html(page(Some("console"))).await);
                let start = marked.find(" data-weave-shell-key").expect("the marks");
                let end = marked.find(" data-weave-shell=").expect("the name");
                let without = format!("{}{}", &marked[..start], &marked[end..]);
                assert_eq!(
                    shortened(&without.replace(" data-weave-shell=\"console\"", "")),
                    shortened(&without_script(&html(page(None)).await))
                );
            }
        }
    }
}

#[tokio::test]
async fn two_servers_with_the_same_app_agree() {
    assert_eq!(framed(app(plain)).await, framed(app(plain)).await);
}

#[tokio::test]
async fn the_name_of_the_shell_counts() {
    let other = || Doc {
        shell: Some("login"),
        ..plain()
    };
    both_differ(app(plain), app(other)).await;
    // An empty name is a name too.
    let empty = || Doc {
        shell: Some(""),
        ..plain()
    };
    both_differ(app(plain), app(empty)).await;
}

/// Two apps on one origin without a package name: only the base path says that
/// they are two (issue 234).
#[tokio::test]
async fn the_base_path_counts() {
    both_differ(app(plain), app(plain).base_path("/admin")).await;
    both_differ(
        app(plain).base_path("/shop"),
        app(plain).base_path("/admin"),
    )
    .await;
    // The way that the prefix comes to the server does not count.
    assert_eq!(
        framed(app(plain).base_path("/")).await,
        framed(app(plain)).await
    );
}

#[tokio::test]
async fn the_attributes_of_html_count() {
    let german = || Doc {
        html: vec![("lang", "de")],
        ..plain()
    };
    both_differ(app(plain), app(german)).await;
    // From the `Head` of a page, as an app puts its user there.
    let user = || Doc {
        region: view! { <Head><html data-user="ada"/></Head> },
        ..plain()
    };
    both_differ(app(plain), app(user)).await;
}

/// The browser reads the first attribute of a name, in any case.
#[tokio::test]
async fn a_second_attribute_of_a_name_does_not_count() {
    let twice = || Doc {
        html: vec![("lang", "en"), ("LANG", "de")],
        ..plain()
    };
    assert_eq!(framed(app(plain)).await, framed(app(twice)).await);
}

#[tokio::test]
async fn the_attributes_of_body_count() {
    let dark = || Doc {
        body: vec![("class", "dark")],
        ..plain()
    };
    let light = || Doc {
        body: vec![("class", "light")],
        ..plain()
    };
    both_differ(app(plain), app(dark)).await;
    both_differ(app(light), app(dark)).await;
}

#[tokio::test]
async fn the_order_of_the_attributes_does_not_count() {
    let one = || Doc {
        html: vec![("lang", "en"), ("dir", "ltr")],
        body: vec![("class", "dark"), ("id", "top")],
        head: view! { <link rel="stylesheet" href="/a.css"/> },
        ..plain()
    };
    let two = || Doc {
        html: vec![("dir", "ltr"), ("lang", "en")],
        body: vec![("id", "top"), ("class", "dark")],
        head: view! { <link href="/a.css" rel="stylesheet"/> },
        ..plain()
    };
    nothing_differs(one, two).await;
}

#[tokio::test]
async fn text_cannot_move_from_one_item_to_the_next() {
    let one = || Doc {
        html: vec![("lang", "en"), ("class", "a")],
        ..plain()
    };
    let two = || Doc {
        html: vec![("lang", "en")],
        body: vec![("class", "a")],
        ..plain()
    };
    both_differ(app(one), app(two)).await;
}

#[tokio::test]
async fn a_base_counts() {
    let base = || Doc {
        head: view! { <base href="/docs/"/> },
        ..plain()
    };
    let other = || Doc {
        head: view! { <base href="/blog/"/> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(base)).await;
    only_the_frame_differs(app(base), app(other)).await;
    let region = || Doc {
        region: view! { <base href="/docs/"/> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(region)).await;
}

#[tokio::test]
async fn a_meta_http_equiv_counts() {
    let slow = || Doc {
        head: view! { <meta http-equiv="refresh" content="60"/> },
        ..plain()
    };
    let fast = || Doc {
        head: view! { <meta http-equiv="refresh" content="5"/> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(slow)).await;
    only_the_frame_differs(app(slow), app(fast)).await;
    // Its timer goes on after a swap, so it counts in the region too.
    let region = || Doc {
        region: view! { <meta http-equiv="refresh" content="5"/> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(region)).await;
}

#[tokio::test]
async fn a_stylesheet_of_the_shell_counts() {
    let sheet = || Doc {
        head: view! { <link rel="stylesheet" href="/a.css"/> },
        ..plain()
    };
    let other = || Doc {
        head: view! { <link rel="stylesheet" href="/b.css"/> },
        ..plain()
    };
    let print = || Doc {
        head: view! { <link rel="stylesheet" href="/a.css" media="print"/> },
        ..plain()
    };
    let in_body = || Doc {
        foot: view! { <link rel="Preload StyleSheet" href="/a.css"/> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(sheet)).await;
    only_the_frame_differs(app(sheet), app(other)).await;
    only_the_frame_differs(app(sheet), app(print)).await;
    only_the_frame_differs(app(plain), app(in_body)).await;
    // A page brings its own one with `Head`.
    let page = || Doc {
        region: view! { <Head><link rel="stylesheet" href="/a.css"/></Head> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(page)).await;
}

#[tokio::test]
async fn the_order_of_the_stylesheets_counts() {
    let one = || Doc {
        head: view! {
            <link rel="stylesheet" href="/a.css"/>
            <link rel="stylesheet" href="/b.css"/>
        },
        ..plain()
    };
    let two = || Doc {
        head: view! {
            <link rel="stylesheet" href="/b.css"/>
            <link rel="stylesheet" href="/a.css"/>
        },
        ..plain()
    };
    only_the_frame_differs(app(one), app(two)).await;
}

#[tokio::test]
async fn the_order_of_the_styles_and_scripts_counts() {
    let styles = || Doc {
        head: view! { <style>"p{margin:0}"</style><style>"p{margin:1px}"</style> },
        ..plain()
    };
    let styles_turned = || Doc {
        head: view! { <style>"p{margin:1px}"</style><style>"p{margin:0}"</style> },
        ..plain()
    };
    only_the_frame_differs(app(styles), app(styles_turned)).await;
    let scripts = || Doc {
        head: view! { <script>"a()"</script><script>"b()"</script> },
        ..plain()
    };
    let scripts_turned = || Doc {
        head: view! { <script>"b()"</script><script>"a()"</script> },
        ..plain()
    };
    only_the_frame_differs(app(scripts), app(scripts_turned)).await;
}

#[tokio::test]
async fn the_case_of_a_name_does_not_count() {
    let upper = || Doc {
        html: vec![("LANG", "en")],
        ..plain()
    };
    nothing_differs(plain, upper).await;
}

#[tokio::test]
async fn the_case_of_rel_and_of_the_name_of_the_shell_does_not_count() {
    let link = || Doc {
        head: el("link")
            .attr("REL", "stylesheet")
            .attr("href", "/a.css")
            .into(),
        ..plain()
    };
    only_the_frame_differs(app(plain), app(link)).await;
    let upper = App::new().route("/", |_: PageRequest| async {
        el("main").attr("DATA-WEAVE-SHELL", "console")
    });
    framed(upper).await;
}

#[tokio::test]
async fn a_style_of_the_shell_counts() {
    let style = || Doc {
        head: view! { <style>"p{margin:0}"</style> },
        ..plain()
    };
    let other = || Doc {
        head: view! { <style>"p{margin:1px}"</style> },
        ..plain()
    };
    let print = || Doc {
        head: view! { <style media="print">"p{margin:0}"</style> },
        ..plain()
    };
    let in_body = || Doc {
        nav: view! { <style>"p{margin:0}"</style> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(style)).await;
    only_the_frame_differs(app(style), app(other)).await;
    only_the_frame_differs(app(style), app(print)).await;
    only_the_frame_differs(app(plain), app(in_body)).await;
}

#[tokio::test]
async fn a_script_of_the_shell_that_runs_counts() {
    let inline = || Doc {
        head: view! { <script>"start(1)"</script> },
        ..plain()
    };
    let other = || Doc {
        head: view! { <script>"start(2)"</script> },
        ..plain()
    };
    let module = || Doc {
        head: view! { <script type="module">"start(1)"</script> },
        ..plain()
    };
    let file = || Doc {
        foot: view! { <script src="/a.js"></script> },
        ..plain()
    };
    let other_file = || Doc {
        foot: view! { <script src="/b.js"></script> },
        ..plain()
    };
    only_the_frame_differs(app(plain), app(inline)).await;
    only_the_frame_differs(app(inline), app(other)).await;
    only_the_frame_differs(app(inline), app(module)).await;
    only_the_frame_differs(app(plain), app(file)).await;
    only_the_frame_differs(app(file), app(other_file)).await;
}

/// A script in an SVG loads its code from `href`.
#[tokio::test]
async fn a_script_of_an_svg_in_the_shell_counts() {
    let one = || Doc {
        foot: view! { <svg><script href="/a.js"></script></svg> },
        ..plain()
    };
    let other = || Doc {
        foot: view! { <svg><script href="/b.js"></script></svg> },
        ..plain()
    };
    let old = || Doc {
        foot: el("svg")
            .child(el("script").attr("xlink:href", "/a.js"))
            .into(),
        ..plain()
    };
    only_the_frame_differs(app(plain), app(one)).await;
    only_the_frame_differs(app(one), app(other)).await;
    only_the_frame_differs(app(plain), app(old)).await;
}

#[tokio::test]
async fn the_text_of_the_form_script_counts() {
    only_the_frame_differs(app(plain), app(plain).enhance_forms(false)).await;
}

#[tokio::test]
async fn the_address_of_the_package_counts_also_without_an_island() {
    only_the_frame_differs(app(plain), app(plain).package("hello")).await;
    only_the_frame_differs(app(plain).package("hello"), app(plain).package("other")).await;
    let pkg = Pkg::with_manifest("frame");
    let hashed = |hash: &str| {
        pkg.manifest(&format!(
            r#"{{"version":1,"package":"hello","hash":"{hash}"}}"#
        ));
        // The router reads the manifest, so it is built before the next one.
        app(plain).package("hello").package_dir(&pkg.0)
    };
    let first = framed(hashed(HASH)).await;
    let second = framed(hashed(PREVIOUS)).await;
    assert_ne!(first.frame, second.frame);
    assert_eq!(first.key, second.key);
    assert_eq!(first, framed(hashed(HASH)).await);
}

#[tokio::test]
async fn the_version_counts() {
    let version = |text: &str| app(plain).version(Version::new(text));
    only_the_frame_differs(app(plain), version("1")).await;
    only_the_frame_differs(version("1"), version("2")).await;
    assert_eq!(framed(version("1")).await, framed(version("1")).await);
}

#[tokio::test]
async fn the_build_of_the_development_mode_counts() {
    only_the_frame_differs(app(plain).dev("1"), app(plain).dev("2")).await;
    assert_eq!(
        framed(app(plain).dev("1")).await,
        framed(app(plain).dev("1")).await
    );
}

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OLD_KEY: &str = "HxweHRsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=";

fn key(text: &str) -> SigningKey {
    SigningKey::from_base64(text).expect("a key")
}

/// The `cookie` header of a browser that is signed in as `user`.
async fn signed_in(sessions: Sessions, user: &'static str) -> String {
    let app = App::new()
        .sessions(sessions)
        .route("/", move |request: PageRequest| async move {
            let user = user.to_owned();
            request
                .start_session(&Login { user })
                .map(|cookie| PageResult::from(view! { <p>"in"</p> }).cookie(cookie))
        });
    let (_, headers, _) = send(app, "/").await;
    let set = headers[SET_COOKIE].to_str().expect("text");
    set.split(';').next().expect("a pair").to_owned()
}

async fn marks_with_cookie(app: App, cookie: &str) -> Marks {
    let (_, _, body) = fetch(app, "/", &[("cookie", cookie)]).await;
    marks_of(std::str::from_utf8(&body).expect("UTF-8"))
}

#[tokio::test]
async fn the_value_of_a_valid_session_counts() {
    let sessions = || Sessions::new(key(KEY));
    let make = || app(plain).sessions(sessions());
    let ada = signed_in(sessions(), "ada").await;
    let bob = signed_in(sessions(), "bob").await;
    let out = framed(make()).await;
    let ada_marks = marks_with_cookie(make(), &ada).await;
    let bob_marks = marks_with_cookie(make(), &bob).await;
    for (one, two) in [
        (&out, &ada_marks),
        (&out, &bob_marks),
        (&ada_marks, &bob_marks),
    ] {
        assert!(one.frame.is_some() && two.frame.is_some());
        assert_ne!(one.frame, two.frame);
        assert_ne!(one.key, two.key);
    }
    assert_eq!(ada_marks, marks_with_cookie(make(), &ada).await);
}

#[tokio::test]
async fn a_renewed_session_with_the_same_value_does_not_count() {
    let day = std::time::Duration::from_secs(24 * 3600);
    let make = || app(plain).sessions(Sessions::new(key(KEY)).also_accept(key(OLD_KEY)));
    let first = signed_in(Sessions::new(key(OLD_KEY)).max_age(day), "ada").await;
    let second = signed_in(Sessions::new(key(KEY)), "ada").await;
    assert_ne!(first, second);
    let marks = marks_with_cookie(make(), &first).await;
    assert!(marks.frame.is_some() && marks != framed(make()).await);
    assert_eq!(marks, marks_with_cookie(make(), &second).await);
}

#[tokio::test]
async fn a_session_that_is_not_valid_does_not_count() {
    let make = || app(plain).sessions(Sessions::new(key(KEY)));
    let out = framed(make()).await;
    let other = signed_in(Sessions::new(key(OLD_KEY)), "ada").await;
    assert_eq!(out, marks_with_cookie(make(), &other).await);
    let ended = signed_in(
        Sessions::new(key(KEY)).max_age(std::time::Duration::ZERO),
        "ada",
    )
    .await;
    assert_eq!(out, marks_with_cookie(make(), &ended).await);
    // An app without sessions does not read the cookie.
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    assert_eq!(
        framed(app(plain)).await,
        marks_with_cookie(app(plain), &ada).await
    );
}

/// The hashes are in the page. Without the signing key, nobody can test a guess
/// of the session value against them.
#[tokio::test]
async fn the_marks_of_a_session_need_the_signing_key() {
    let make = |sessions: Sessions| app(plain).sessions(sessions);
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let one = marks_with_cookie(make(Sessions::new(key(KEY))), &ada).await;
    // The same cookie and the same value, and another current key.
    let changed = Sessions::new(key(OLD_KEY)).also_accept(key(KEY));
    let two = marks_with_cookie(make(changed), &ada).await;
    assert_ne!(one.key, two.key);
    assert_ne!(one.frame, two.frame);
    // Without a session, the key does not count.
    assert_eq!(
        framed(make(Sessions::new(key(KEY)))).await,
        framed(make(Sessions::new(key(OLD_KEY)))).await
    );
}

// Decision 5: what does not change the frame.

#[tokio::test]
async fn the_content_of_the_region_does_not_count() {
    nothing_differs(plain, || Doc {
        region: view! {
            <h1>"Reports"</h1>
            <form method="post"><button>"Send"</button></form>
            <link rel="stylesheet" href="/region.css"/>
            <script type="application/ld+json">"{}"</script>
            <style></style>
        },
        ..plain()
    })
    .await;
}

#[tokio::test]
async fn the_metadata_does_not_count() {
    nothing_differs(plain, || Doc {
        region: view! {
            <Head>
                <title>"Reports"</title>
                <meta name="description" content="All reports"/>
                <meta property="og:title" content="Reports"/>
                <link rel="canonical" href="https://example.com/reports"/>
                <link rel="preload" href="/a.woff2"/>
                <script type="application/ld+json">"{}"</script>
            </Head>
        },
        ..plain()
    })
    .await;
    let site = || Site::new("https://example.com").expect("a site");
    let with_meta = App::new().site(site()).route("/", |_: PageRequest| async {
        PageResult::from(plain().build()).meta(Metadata::new("Reports").description("All reports"))
    });
    assert_eq!(
        framed(app(plain).site(site())).await,
        framed(with_meta).await
    );
}

#[tokio::test]
async fn aria_current_does_not_count() {
    nothing_differs(plain, || Doc {
        nav: view! { <a href="/" aria-current="page">"Home"</a> },
        ..plain()
    })
    .await;
}

fn badge(count: u32) -> View {
    fn body(count: u32) -> View {
        view! { <b>{count.to_string()}</b> }
    }
    island("Badge", count, body)
}

#[tokio::test]
async fn the_props_of_an_island_in_the_shell_do_not_count() {
    nothing_differs(
        || Doc {
            nav: badge(1),
            ..plain()
        },
        || Doc {
            nav: badge(2),
            ..plain()
        },
    )
    .await;
}

#[tokio::test]
async fn a_first_island_does_not_count() {
    nothing_differs(plain, || Doc {
        region: badge(1),
        ..plain()
    })
    .await;
}

fn suspense(content: View, wait: bool) -> View {
    let content = async move {
        if wait {
            tokio::task::yield_now().await;
        }
        content
    };
    Suspense(SuspenseProps {
        fallback: "wait".into(),
        content: content.into(),
        error: "error".into(),
    })
}

#[tokio::test]
async fn a_boundary_does_not_count_whether_it_waits_or_not() {
    let ready = || Doc {
        nav: suspense(view! { <p>"menu"</p> }, false),
        region: suspense(view! { <p>"text"</p> }, false),
        ..plain()
    };
    let waits = || Doc {
        nav: suspense(view! { <p>"menu"</p> }, true),
        region: suspense(badge(1), true),
        ..plain()
    };
    nothing_differs(plain, ready).await;
    nothing_differs(plain, waits).await;
    let page = html(app(waits)).await;
    assert!(page.contains("<weave-part"), "it streams: {page}");
    assert!(page.ends_with("</body></html>"), "{page}");
    let whole = app(waits).streaming(false);
    assert_eq!(framed(app(waits)).await, framed(whole).await);
}

#[tokio::test]
async fn a_streamed_page_and_a_whole_one_agree_under_strict_style_attributes() {
    let waits = || Doc {
        nav: suspense(badge(1), true),
        region: suspense(badge(2), true),
        ..plain()
    };
    let make = || with_islands(app(waits)).security(strict());
    let page = html(make()).await;
    assert!(page.contains("<weave-part"), "it streams: {page}");
    assert_eq!(framed(make()).await, framed(make().streaming(false)).await);
}

/// A fallback is in the first part only when its boundary waits.
#[tokio::test]
async fn a_style_in_a_fallback_counts_only_when_the_boundary_waits() {
    fn boundary(wait: bool) -> View {
        let content = async move {
            if wait {
                tokio::task::yield_now().await;
            }
            view! { <p>"content"</p> }
        };
        Suspense(SuspenseProps {
            fallback: view! { <style>"p{margin:0}"</style> }.into(),
            content: content.into(),
            error: "error".into(),
        })
    }
    let waits = || Doc {
        region: boundary(true),
        ..plain()
    };
    let ready = || Doc {
        region: boundary(false),
        ..plain()
    };
    no_frame(app(waits)).await;
    framed(app(waits).streaming(false)).await;
    framed(app(ready)).await;
}

/// The frame is sent before the late part.
#[tokio::test]
async fn a_style_and_a_script_in_a_late_part_do_not_count() {
    fn code() -> View {
        view! { <style>"p{margin:0}"</style><script>"start()"</script> }
    }
    let shell = || Doc {
        nav: suspense(code(), true),
        ..plain()
    };
    let region = || Doc {
        region: suspense(code(), true),
        ..plain()
    };
    nothing_differs(plain, shell).await;
    nothing_differs(plain, region).await;
}

#[tokio::test]
async fn a_component_style_does_not_count() {
    nothing_differs(plain, || Doc {
        region: view! { <p class=card::card>"card"</p> },
        ..plain()
    })
    .await;
    let sheets: Vec<&StyleSheet> = weave::render(view! { <p class=card::card></p> }).sheets;
    assert_eq!(sheets.len(), 1);
}

#[tokio::test]
async fn a_part_of_the_shell_that_was_not_written_does_not_count() {
    // The boundary writes a style, then it panics, so the page has its error.
    let broken = || {
        let panics = View::Dynamic(Box::new(|| panic!("broken")));
        Doc {
            nav: suspense(view! { <style>"p{margin:0}"</style>{panics} }, false),
            ..plain()
        }
    };
    assert!(html(app(broken)).await.contains(">error</weave-suspense>"));
    nothing_differs(plain, broken).await;
}

#[tokio::test]
async fn the_status_does_not_count() {
    let make = || {
        app(plain)
            .route("/fail", |_: PageRequest| async {
                PageResult::Error("broken".to_owned())
            })
            .route("/422", |_: PageRequest| async {
                PageResult::from(plain().build()).status(422)
            })
            .not_found(|_: PageRequest| async { plain().build() })
            .error(|_: PageRequest| async { plain().build() })
    };
    let marks = framed(make()).await;
    for (path, status) in [("/missing", 404), ("/fail", 500), ("/422", 422)] {
        let (got, _, body) = send(make(), path).await;
        assert_eq!(got, status);
        assert_eq!(marks_of(&body), marks, "{path}");
    }
    let (_, _, body) = send(app(plain), "/missing").await;
    assert!(!body.contains("data-weave-"), "a built-in page: {body}");
}

#[tokio::test]
async fn the_marks_are_on_the_tag_also_after_a_line_break_in_a_pre() {
    let nested = App::new().route("/", |_: PageRequest| async {
        let main = el("main").attr("data-weave-shell", "console");
        el("body").child(el("pre").child("\n").child(main))
    });
    let html = html(nested).await;
    assert!(
        html.contains("<pre>\n\n<main data-weave-shell-key=\""),
        "{html}"
    );
}

// Strict style attributes.

const RULE: &str = "<style>weave-island{display:contents}</style>";

#[tokio::test]
async fn a_marked_page_of_an_app_with_islands_has_the_rule_for_them() {
    let marked = html(with_islands(app(plain)).security(strict())).await;
    assert_eq!(marked.matches(RULE).count(), 1, "{marked}");
    let bare = || Doc {
        shell: None,
        ..plain()
    };
    for page in [
        with_islands(app(bare)).security(strict()),
        with_islands(app(plain)),
        app(plain).security(strict()),
    ] {
        let page = html(page).await;
        assert!(!page.contains(RULE), "{page}");
    }
}

// Decision 6: no frame.

#[tokio::test]
async fn a_style_in_the_region_takes_the_frame_away() {
    let doc = || Doc {
        region: view! { <style>"p{margin:0}"</style> },
        ..plain()
    };
    no_frame(app(doc)).await;
    no_frame(app(doc).security(Security::new().csp(Csp::new()))).await;
    no_frame(app(doc).security(strict())).await;
    let key = |marks: Marks| marks.key;
    assert_eq!(
        key(marks_of(&html(app(doc)).await)),
        key(framed(app(plain)).await)
    );
}

#[tokio::test]
async fn a_script_in_the_region_that_runs_takes_the_frame_away() {
    no_frame(app(|| Doc {
        region: view! { <p><script>"start()"</script></p> },
        ..plain()
    }))
    .await;
    no_frame(app(|| Doc {
        region: view! { <script src="/a.js"></script> },
        ..plain()
    }))
    .await;
    no_frame(app(|| Doc {
        region: view! { <script type="module">"start()"</script> },
        ..plain()
    }))
    .await;
}

#[tokio::test]
async fn a_script_of_an_svg_in_the_region_takes_the_frame_away() {
    no_frame(app(|| Doc {
        region: view! { <svg><script href="/a.js"></script></svg> },
        ..plain()
    }))
    .await;
    // Another attribute comes after the address.
    no_frame(app(|| Doc {
        region: view! { <svg><script href="/a.js" id="x"></script></svg> },
        ..plain()
    }))
    .await;
    no_frame(app(|| Doc {
        region: el("svg")
            .child(el("script").attr("XLINK:HREF", "/a.js"))
            .into(),
        ..plain()
    }))
    .await;
}

#[tokio::test]
async fn a_style_in_an_island_or_a_ready_boundary_of_the_region_takes_the_frame_away() {
    fn styled(_: ()) -> View {
        view! { <style>"p{margin:0}"</style> }
    }
    no_frame(app(|| Doc {
        region: island("Styled", (), styled),
        ..plain()
    }))
    .await;
    no_frame(app(|| Doc {
        region: suspense(styled(()), false),
        ..plain()
    }))
    .await;
}

#[tokio::test]
async fn a_policy_of_the_page_takes_the_frame_away() {
    for name in [
        "content-security-policy",
        "content-security-policy-report-only",
    ] {
        let own = |result: PageResult| result.header(name, "default-src 'self'");
        let page = App::new().route("/", move |_: PageRequest| async move {
            own(PageResult::from(plain().build()))
        });
        no_frame(page).await;
        // The 404 page gets the headers of the page that was not found.
        let missing = App::new()
            .route("/", move |_: PageRequest| async move {
                own(PageResult::NotFound)
            })
            .not_found(|_: PageRequest| async { plain().build() });
        no_frame(missing).await;
        // The special pages with a policy of their own.
        let special = || {
            App::new()
                .route("/", |_: PageRequest| async { PageResult::NotFound })
                .route("/fail", |_: PageRequest| async {
                    PageResult::Error("broken".to_owned())
                })
                .not_found(
                    move |_: PageRequest| async move { own(PageResult::from(plain().build())) },
                )
                .error(move |_: PageRequest| async move { own(PageResult::from(plain().build())) })
        };
        no_frame(special()).await;
        for path in ["/missing", "/fail"] {
            let (_, _, body) = send(special(), path).await;
            let marks = marks_of(&body);
            assert!(marks.frame.is_none() && marks.key.is_some(), "{body}");
        }
    }
    // Another header, and the policy of the app, leave it.
    let other = App::new().route("/", |_: PageRequest| async {
        PageResult::from(plain().build()).header("cache-control", "no-store")
    });
    assert_eq!(framed(other).await, framed(app(plain)).await);
    let policy = app(plain).security(Security::new().csp(Csp::new()));
    framed(policy).await;
}

// Decision 6: a response that changes the session.

/// What the page does to the session.
#[derive(Clone, Copy, Debug)]
enum Change {
    Nothing,
    SignOut,
    SignIn(&'static str),
    /// A cookie with a right value, which the browser deletes at once.
    Expire,
    /// Both cookies, and the browser keeps the last one.
    SignOutAndIn(&'static str),
}

impl Change {
    fn apply(self, request: &PageRequest, mut result: PageResult) -> PageResult {
        let start = |user: &str| {
            let user = user.to_owned();
            request.start_session(&Login { user }).expect("a cookie")
        };
        match self {
            Change::Nothing => {}
            Change::SignOut => result = result.cookie(request.end_session()),
            Change::SignIn(user) => result = result.cookie(start(user)),
            Change::Expire => {
                result = result.cookie(start("ada").max_age(std::time::Duration::ZERO));
            }
            Change::SignOutAndIn(user) => {
                result = result.cookie(request.end_session()).cookie(start(user));
            }
        }
        result
    }
}

/// `/` changes the session in this way. So does `/gone`, which is not found,
/// and the 404 page changes it for `/special`.
fn changing(change: Change) -> App {
    App::new()
        .sessions(Sessions::new(key(KEY)))
        .route("/", move |request: PageRequest| async move {
            change.apply(&request, plain().build().into())
        })
        .route("/gone", move |request: PageRequest| async move {
            change.apply(&request, PageResult::NotFound)
        })
        .route("/special", |_: PageRequest| async { PageResult::NotFound })
        .not_found(move |request: PageRequest| async move {
            let result = PageResult::from(plain().build());
            if request.path() == "/special" {
                change.apply(&request, result)
            } else {
                result
            }
        })
}

async fn marks_at(change: Change, path: &str, cookie: Option<&str>) -> Marks {
    let headers: Vec<_> = cookie
        .map(|cookie| ("cookie", cookie))
        .into_iter()
        .collect();
    let (_, _, body) = fetch(changing(change), path, &headers).await;
    marks_of(std::str::from_utf8(&body).expect("UTF-8"))
}

#[tokio::test]
async fn a_response_that_changes_the_session_has_no_frame() {
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let ada = Some(ada.as_str());
    for path in ["/", "/gone", "/special"] {
        for (change, cookie) in [
            (Change::SignOut, ada),
            (Change::Expire, ada),
            (Change::SignIn("ada"), None),
            (Change::SignIn("bob"), ada),
            (Change::SignOutAndIn("bob"), ada),
        ] {
            let marks = marks_at(change, path, cookie).await;
            let before = marks_at(Change::Nothing, path, cookie).await;
            assert_eq!(marks.frame, None, "{change:?} {path}");
            assert!(marks.key.is_some(), "{change:?} {path}");
            assert_ne!(marks.key, before.key, "{change:?} {path}");
        }
    }
}

/// A form on such a page that leads through a redirect must load a whole page:
/// its key is not the key of any page that leaves the session as it is.
#[tokio::test]
async fn the_key_of_a_changed_session_is_the_key_of_no_other_page() {
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let bob = signed_in(Sessions::new(key(KEY)), "bob").await;
    let sign_in = marks_at(Change::SignIn("bob"), "/", None).await;
    let sign_out = marks_at(Change::SignOut, "/", Some(&bob)).await;
    for cookie in [None, Some(ada.as_str()), Some(bob.as_str())] {
        let other = marks_at(Change::Nothing, "/", cookie).await;
        assert_ne!(sign_in.key, other.key, "{cookie:?}");
        assert_ne!(sign_out.key, other.key, "{cookie:?}");
    }
    assert_ne!(sign_in.key, sign_out.key);
    // Two servers agree.
    assert_eq!(sign_in, marks_at(Change::SignIn("bob"), "/", None).await);
}

#[tokio::test]
async fn the_key_has_the_new_value_of_the_session() {
    let ada = marks_at(Change::SignIn("ada"), "/", None).await;
    let bob = marks_at(Change::SignIn("bob"), "/", None).await;
    assert_ne!(ada.key, bob.key);
}

/// The browser gets the cookie of the page after the one of the 404 page.
#[tokio::test]
async fn the_key_has_the_session_of_the_page_before_the_one_of_the_404_page() {
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let app = App::new()
        .sessions(Sessions::new(key(KEY)))
        .route("/", |request: PageRequest| async move {
            Change::SignIn("bob").apply(&request, PageResult::NotFound)
        })
        .not_found(|request: PageRequest| async move {
            Change::SignOut.apply(&request, plain().build().into())
        });
    let both = marks_with_cookie(app, &ada).await;
    let bob = marks_at(Change::SignIn("bob"), "/", Some(&ada)).await;
    assert_eq!(both, bob);
}

/// A header that the app writes itself.
#[tokio::test]
async fn a_max_age_of_zero_in_any_case_ends_the_session() {
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let set = format!("{ada}; path=/; secure; max-age=0");
    let app = App::new()
        .sessions(Sessions::new(key(KEY)))
        .route("/", move |_: PageRequest| {
            let result = PageResult::from(plain().build()).header("set-cookie", &set);
            async move { result }
        });
    let marks = marks_with_cookie(app, &ada).await;
    assert_eq!(marks.frame, None);
}

#[tokio::test]
async fn a_response_that_keeps_the_session_value_keeps_the_frame() {
    let ada = signed_in(Sessions::new(key(KEY)), "ada").await;
    let ada = Some(ada.as_str());
    for path in ["/", "/gone", "/special"] {
        for (change, cookie) in [
            // A renewal.
            (Change::SignIn("ada"), ada),
            (Change::SignOutAndIn("ada"), ada),
            // There is no session to end.
            (Change::SignOut, None),
            (Change::Expire, None),
        ] {
            let marks = marks_at(change, path, cookie).await;
            assert!(marks.frame.is_some(), "{change:?} {path}");
            assert_eq!(
                marks,
                marks_at(Change::Nothing, path, cookie).await,
                "{change:?} {path}"
            );
        }
    }
}

// Where the attribute does nothing.

/// The page has no marks, and its bytes are the ones of the renderer.
async fn does_nothing(app: App) {
    let html = html(app).await;
    assert!(html.contains("data-weave-shell=\"console\""), "{html}");
    assert!(!html.contains("data-weave-frame"), "{html}");
    assert!(!html.contains("data-weave-shell-key"), "{html}");
}

fn marked(text: &'static str) -> View {
    view! { <main data-weave-shell="console">{text}</main> }
}

fn page_of(view: fn() -> View) -> App {
    App::new().route("/", move |_: PageRequest| async move {
        view! { <html><head></head><body>{view()}</body></html> }
    })
}

fn in_island() -> View {
    island("Whole", (), |()| marked("island"))
}

fn ready() -> View {
    suspense(marked("ready"), false)
}

fn late() -> View {
    suspense(marked("late"), true)
}

fn fallback() -> View {
    Suspense(SuspenseProps {
        fallback: marked("fallback").into(),
        content: async {
            tokio::task::yield_now().await;
            view! { <p>"content"</p> }
        }
        .into(),
        error: "error".into(),
    })
}

fn second() -> View {
    view! { <main>"first"</main>{marked("second")} }
}

#[tokio::test]
async fn the_attribute_does_nothing_in_an_island() {
    does_nothing(page_of(in_island)).await;
}

#[tokio::test]
async fn the_attribute_does_nothing_in_a_boundary() {
    does_nothing(page_of(ready)).await;
    does_nothing(page_of(late)).await;
    does_nothing(page_of(late).streaming(false)).await;
    does_nothing(page_of(fallback)).await;
}

#[tokio::test]
async fn the_attribute_does_nothing_on_a_second_main() {
    does_nothing(page_of(second)).await;
    // The first one keeps its marks: `marks_of` counts them.
    let two = page_of(|| view! { {marked("first")}{marked("second")} });
    framed(two).await;
}

/// Otherwise the speed of the server would decide which one is the first.
#[tokio::test]
async fn a_main_in_a_boundary_or_an_island_is_not_the_first_one() {
    fn early() -> View {
        view! { <main>"early"</main> }
    }
    let navs: [fn() -> View; 3] = [
        || suspense(early(), false),
        || suspense(early(), true),
        || island("Early", (), |()| early()),
    ];
    let marks = framed(app(plain)).await;
    for nav in navs {
        let page = App::new().route("/", move |_: PageRequest| async move {
            Doc {
                nav: nav(),
                ..plain()
            }
            .build()
        });
        let body = html(page).await;
        let at = body.find("<main data-weave-shell-key").expect("the marks");
        assert_eq!(marks_of(&body[at..]), marks, "{body}");
    }
}

// The messages of the server.

fn styled() -> Doc {
    Doc {
        region: view! { <style>"p{margin:0}"</style> },
        ..plain()
    }
}

async fn reported(case: &str) {
    match case {
        "island" => _ = html(page_of(in_island)).await,
        "ready" => _ = html(page_of(ready)).await,
        "late" => _ = html(page_of(late)).await,
        "fallback" => _ = html(page_of(fallback)).await,
        "second" => _ = html(page_of(second)).await,
        "good" => _ = html(app(plain)).await,
        "special" | "routes" => {
            // One router, as on a server.
            let router = App::new()
                .route("/styled/{id}", |_: PageRequest| async { styled().build() })
                .route("/own", |_: PageRequest| async {
                    PageResult::from(plain().build())
                        .header("content-security-policy", "default-src 'self'")
                })
                .route("/item/{id}", |request: PageRequest| async move {
                    match request.param("id") {
                        Some("gone") => PageResult::NotFound,
                        Some("broken") => PageResult::Error("broken".to_owned()),
                        Some("own") => PageResult::NotFound
                            .header("content-security-policy", "default-src 'self'"),
                        _ => PageResult::from(styled().build()),
                    }
                })
                .not_found(|_: PageRequest| async { styled().build() })
                .error(|_: PageRequest| async { styled().build() })
                .into_router();
            let paths: &[&str] = if case == "special" {
                &["/item/own", "/item/own", "/item/1", "/item/2"]
            } else {
                &[
                    "/styled/1",
                    "/styled/2",
                    "/own",
                    "/own",
                    "/item/gone",
                    "/no/1",
                    "/no/2",
                    "/item/broken",
                    "/item/broken",
                ]
            };
            for path in paths.iter().copied() {
                let request = axum::http::Request::get(path)
                    .body(axum::body::Body::empty())
                    .expect("a request");
                tower::ServiceExt::oneshot(router.clone(), request)
                    .await
                    .expect("an answer");
            }
        }
        other => panic!("no case {other}"),
    }
}

#[test]
fn the_server_says_what_does_nothing_and_why_a_page_has_no_frame() {
    const CHILD: &str = "WEAVE_FRAME_TEST_CHILD";
    if let Some(case) = std::env::var_os(CHILD) {
        tokio::runtime::Runtime::new()
            .expect("a runtime")
            .block_on(reported(case.to_str().expect("a case")));
        return;
    }
    let run = |case: &str| {
        let out = Command::new(std::env::current_exe().expect("the test program"))
            .env(CHILD, case)
            .args([
                "--exact",
                "frame::the_server_says_what_does_nothing_and_why_a_page_has_no_frame",
                "--nocapture",
            ])
            .output()
            .expect("the test program runs");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    for case in ["island", "ready", "late", "fallback", "second"] {
        let error = run(case);
        let lines = error.lines().filter(|line| {
            line.starts_with("weave: /: ") && line.contains("`data-weave-shell` does nothing")
        });
        assert_eq!(lines.count(), 1, "{case}: {error}");
    }
    assert!(!run("good").contains("weave: "));

    let error = run("routes");
    let count = |text: &str| error.lines().filter(|line| line.contains(text)).count();
    assert_eq!(count("has no frame"), 4, "{error}");
    assert_eq!(count("weave: /styled/{id}: "), 1, "{error}");
    assert_eq!(count("weave: /own: "), 1, "{error}");
    assert_eq!(count("weave: the 404 page: "), 1, "{error}");
    assert_eq!(count("weave: the error page: "), 1, "{error}");

    // One message for each reason: the policy of the route, then its `<style>`.
    let error = run("special");
    let count = |text: &str| error.lines().filter(|line| line.contains(text)).count();
    assert_eq!(
        count("weave: /item/{id}: the page has no frame"),
        2,
        "{error}"
    );
    assert_eq!(
        count("weave: /item/{id}: the page has no frame, because it sets"),
        1
    );
}

// The static export.

#[tokio::test]
async fn a_file_of_the_static_export_has_the_frame_of_the_server() {
    let make = || with_islands(app(plain)).security(strict());
    let out = Temp::new("frame");
    let public = Temp::new("frame-public");
    let pkg = Pkg::with_manifest("frame-export");
    let make = || {
        make()
            .public_dir(public.join(""))
            .package_dir(&pkg.0)
            .version(Version::new("1"))
    };
    make().export(out.join("site")).await.expect("the export");
    let file = out.read("site/index.html");
    assert_eq!(marks_of(&file), framed(make()).await);
}

// A page without the attribute.

/// The page with short texts for what is long or differs for each answer: the
/// ids of the boundaries, and the scripts of weave. The policy has the hashes of
/// these scripts.
fn shortened(html: &str) -> String {
    let between = |html: &str, start: &str, end: &str, text: &dyn Fn(&str) -> String| {
        let mut parts = html.split(start);
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (inner, rest) = part.split_once(end).expect("the end");
            out.push_str(&format!("{start}{}{end}{rest}", text(inner)));
        }
        out
    };
    let html = between(html, "<script>(()=>{", "</script>", &|text| {
        format!("{} bytes", text.len())
    });
    between(&html, "data-weave-id=\"", "\"", &|_| "ID".to_owned())
}

fn listed(headers: &HeaderMap) -> String {
    headers
        .iter()
        .filter(|(name, _)| *name != "content-length")
        .map(|(name, value)| format!("{name}: {}\n", value.to_str().expect("text")))
        .collect()
}

/// Everything that a marked page looks at, on a page without the attribute. The
/// expected text was written by the server before it knew the attribute.
#[tokio::test]
async fn a_page_without_the_attribute_is_byte_for_byte_the_same() {
    fn full() -> Doc {
        Doc {
            shell: None,
            html: vec![("lang", "en"), ("dir", "ltr")],
            body: vec![("class", "dark")],
            head: view! {
                <base href="/"/>
                <meta http-equiv="x-ua-compatible" content="IE=edge"/>
                <link rel="stylesheet" href="/a.css"/>
                <style>"p{margin:0}"</style>
                <script>"start()"</script>
            },
            nav: badge(1),
            region: view! {
                <form method="post"><button>"Send"</button></form>
                <style>"b{margin:0}"</style>
                <script>"more()"</script>
                {suspense(view! { <p>"ready"</p> }, false)}
            },
            foot: view! { <script src="/a.js"></script> },
        }
    }
    fn streams() -> Doc {
        Doc {
            foot: suspense(view! { <main>"late"</main> }, true),
            ..full()
        }
    }
    let own = || {
        App::new().route("/", |_: PageRequest| async {
            PageResult::from(full().build()).header("content-security-policy", "default-src 'self'")
        })
    };
    let dressed = |app: App, security: Security| {
        with_islands(app)
            .security(security)
            .sessions(Sessions::new(key(KEY)))
            .version(Version::new("1"))
            .base_path("/team")
    };
    let cases = [
        ("plain", app(full)),
        (
            "policy",
            dressed(app(full), Security::new().csp(Csp::new())),
        ),
        ("strict", dressed(app(full), strict())),
        ("streams", dressed(app(streams), strict())),
        ("own policy", own()),
    ];
    let mut actual = String::new();
    for (name, app) in cases {
        let (status, headers, body) = send(app, "/").await;
        actual.push_str(&format!("== {name}\n{}\n", status.as_u16()));
        actual.push_str(&listed(&headers));
        actual.push_str(&shortened(&body));
        actual.push('\n');
    }
    if std::env::var_os("PRINT_UNCHANGED").is_some() {
        println!("{actual}");
    }
    assert_eq!(actual, include_str!("unmarked.txt"));
}
