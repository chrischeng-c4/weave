//! Two apps on one host (docs/operations/small-browser-file.md): `hello` as
//! `/shop` and `guide` as `/admin`, each with its own package and public folder.
//! They run in one program, or as two programs behind a front that sends each
//! prefix to its own router.

use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, PageRequest, PageResult, Sessions, SigningKey, View, join_base_path, view};

use super::text;

const SHOP_HASH: &str = "1111111111111111";
const ADMIN_HASH: &str = "2222222222222222";
/// The bytes 0 to 31 and 32 to 63, as base64.
const SHOP_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const ADMIN_KEY: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";

/// The package and public folders of one app. Removed when dropped.
struct Folders(PathBuf);

impl Folders {
    fn new(case: &str, package: &str, hash: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("weave-two-{case}-{package}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("pkg").join(hash);
        std::fs::create_dir_all(&folder).expect("the folder can be made");
        std::fs::create_dir_all(root.join("public")).expect("the folder can be made");
        let write = |path: &Path, text: &str| {
            std::fs::write(path, text).expect("the file can be written");
        };
        write(
            &folder.join(format!("{package}.js")),
            &format!("// {package}"),
        );
        write(&folder.join(format!("{package}_bg.wasm")), package);
        write(
            &root.join("pkg/weave-manifest.json"),
            &format!(r#"{{"version":1,"package":"{package}","hash":"{hash}"}}"#),
        );
        write(&root.join("public/name.txt"), package);
        Self(root)
    }

    fn on(&self, app: App) -> App {
        app.package_dir(self.0.join("pkg"))
            .public_dir(self.0.join("public"))
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The pages that the tests add to both apps.
fn with_probes(app: App) -> App {
    app.route("/me", |request: PageRequest| async move {
        let who = request.session::<String>();
        let who = who.unwrap_or_else(|| "nobody".to_owned());
        view! { <p id="who">{who}</p> }
    })
    .route("/login", |request: PageRequest| async move {
        let cookie = request.start_session(&"ada".to_owned());
        let cookie = cookie.expect("the app has sessions");
        PageResult::from(view! { <p>"Signed in"</p> }).cookie(cookie)
    })
    .route("/to-other", |_| async {
        PageResult::Redirect("/admin/".into())
    })
    .route("/leave", |_| async {
        PageResult::ExternalRedirect("https://example.com/admin/".into())
    })
    .route("/send", |_| async {
        view! { <p>"Form"</p> }
    })
    .action("/send", |_| async {
        view! { <p>"Sent"</p> }
    })
    .route("/links", |request: PageRequest| async move {
        let own = request.href("/admin/");
        view! { <a id="own" href=own>"own"</a> <a id="other" href="/admin/">"other"</a> }
    })
}

fn sessions(key: &str) -> Sessions {
    Sessions::new(SigningKey::from_base64(key).expect("a key"))
}

struct Two {
    shop: Folders,
    admin: Folders,
}

impl Two {
    fn new(case: &str) -> Self {
        Self {
            shop: Folders::new(case, "hello", SHOP_HASH),
            admin: Folders::new(case, "guide", ADMIN_HASH),
        }
    }

    fn shop(&self) -> App {
        self.shop.on(with_probes(hello::app()))
    }

    fn admin(&self) -> App {
        self.admin.on(with_probes(guide::app()))
    }
}

/// The two ways of the guide.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// One program: the two routers merged.
    OneProgram,
    /// Two programs. The front takes the prefix away.
    Strips,
    /// Two programs. The front sends the path as it is.
    Forwards,
}

const WAYS: [Way; 3] = [Way::OneProgram, Way::Strips, Way::Forwards];

/// What the browser talks to.
enum Host {
    One(Router),
    Front {
        shop: Router,
        admin: Router,
        strips: bool,
    },
}

impl Host {
    fn new(way: Way, shop: App, admin: App) -> Self {
        match way {
            Way::OneProgram => Self::One(
                shop.base_path_nested("/shop")
                    .into_router()
                    .merge(admin.base_path_nested("/admin").into_router()),
            ),
            Way::Strips => Self::Front {
                shop: shop.base_path("/shop").into_router(),
                admin: admin.base_path("/admin").into_router(),
                strips: true,
            },
            Way::Forwards => Self::Front {
                shop: shop.base_path_nested("/shop").into_router(),
                admin: admin.base_path_nested("/admin").into_router(),
                strips: false,
            },
        }
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, String) {
        let (router, path) = match self {
            Self::One(router) => (router, path.to_owned()),
            Self::Front {
                shop,
                admin,
                strips,
            } => {
                let (router, rest) = [(shop, "/shop"), (admin, "/admin")]
                    .into_iter()
                    .find_map(|(router, prefix)| {
                        let rest = path.strip_prefix(prefix)?;
                        (rest.is_empty() || rest.starts_with(['/', '?'])).then_some((router, rest))
                    })
                    .expect("the front has a program for the path");
                let path = match (*strips, rest.starts_with('/')) {
                    (false, _) => path.to_owned(),
                    (true, true) => rest.to_owned(),
                    (true, false) => format!("/{rest}"),
                };
                (router, path)
            }
        };
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::empty()).expect("the request is valid");
        let response = router.clone().oneshot(request).await;
        let response = response.expect("the router does not fail");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await;
        let bytes = bytes.expect("the body can be read").to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    async fn get(&self, path: &str) -> (StatusCode, HeaderMap, String) {
        self.ask(Method::GET, path, &[]).await
    }
}

fn loader(prefix: &str, hash: &str, package: &str) -> String {
    format!(
        "import init from \"{prefix}/_weave/{hash}/{package}.js\";\
         init({{module_or_path:\"{prefix}/_weave/{hash}/{package}_bg.wasm\"}});"
    )
}

#[tokio::test]
async fn each_app_has_its_own_pages() {
    let two = Two::new("pages");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        for home in ["/shop", "/shop/", "/shop/?q=1"] {
            let (status, _, body) = host.get(home).await;
            assert_eq!(status, StatusCode::OK, "{way:?} {home}");
            assert!(
                body.contains("<title>Hello, weave</title>"),
                "{way:?} {home}"
            );
            // A link that a view writes as text does not get the prefix.
            assert!(body.contains("href=\"/counter\""), "{way:?} {home}: {body}");
        }
        let (status, _, body) = host.get("/admin/").await;
        assert_eq!(status, StatusCode::OK, "{way:?}");
        assert!(body.contains("Weave guide"), "{way:?}: {body}");
    }
}

#[tokio::test]
async fn each_app_loads_and_serves_its_own_package() {
    let two = Two::new("packages");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        for (page, prefix, hash, package, other) in [
            ("/shop/counter", "/shop", SHOP_HASH, "hello", "guide"),
            ("/admin/controls", "/admin", ADMIN_HASH, "guide", "hello"),
        ] {
            let (_, _, body) = host.get(page).await;
            assert!(
                body.contains(&loader(prefix, hash, package)),
                "{way:?} {page}: {body}"
            );
            let file = format!("{prefix}/_weave/{hash}/{package}_bg.wasm");
            let (status, _, body) = host.get(&file).await;
            assert_eq!(
                (status, body.as_str()),
                (StatusCode::OK, package),
                "{way:?}"
            );
            let file = format!("{prefix}/_weave/{hash}/{other}_bg.wasm");
            let (status, _, _) = host.get(&file).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{way:?} {file}");
        }
        let (status, _, _) = host
            .get(&format!("/shop/_weave/{ADMIN_HASH}/guide_bg.wasm"))
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{way:?}");
    }
}

#[tokio::test]
async fn each_app_serves_its_own_static_files() {
    let two = Two::new("files");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        for (path, content) in [("/shop/name.txt", "hello"), ("/admin/name.txt", "guide")] {
            let (status, _, body) = host.get(path).await;
            assert_eq!(
                (status, body.as_str()),
                (StatusCode::OK, content),
                "{way:?}"
            );
        }
    }
}

#[tokio::test]
async fn each_app_has_its_own_404_page() {
    let two = Two::new("missing");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        let (status, _, admin) = host.get("/admin/nothing").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{way:?}");
        assert!(admin.contains("There is no page at"), "{way:?}: {admin}");
        let (status, _, shop) = host.get("/shop/nothing").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{way:?}");
        assert!(shop.contains("404 Not found"), "{way:?}: {shop}");
    }
    let host = Host::new(Way::OneProgram, two.shop(), two.admin());
    let (status, _, body) = host.get("/nothing").await;
    assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, ""));
}

/// The guide says that each app needs `package_dir`: the folder of the other
/// app gives no package.
#[tokio::test]
async fn the_package_folder_of_the_other_app_gives_no_package() {
    let two = Two::new("folder");
    let admin = two.shop.on(guide::app());
    let host = Host::new(Way::OneProgram, two.shop(), admin);
    // The manifest names another package, so the page asks for the plain name.
    let (_, _, body) = host.get("/admin/controls").await;
    let file = "/admin/_weave/guide_bg.wasm";
    assert!(body.contains(file), "{body}");
    assert_eq!(host.get(file).await.0, StatusCode::NOT_FOUND);
}

/// The `name=value` pair that a sign-in sets, and its whole header.
async fn sign_in(host: &Host, prefix: &str) -> (String, String) {
    let (_, headers, _) = host.get(&format!("{prefix}/login")).await;
    let cookie = text(&headers, SET_COOKIE).to_owned();
    let pair = cookie.split(';').next().expect("a pair").to_owned();
    (pair, cookie)
}

/// Who `prefix` says the request with this cookie is.
async fn who(host: &Host, prefix: &str, cookie: &str) -> String {
    let path = format!("{prefix}/me");
    let (_, _, body) = host
        .ask(Method::GET, &path, &[(COOKIE.as_str(), cookie)])
        .await;
    let start = body.find("id=\"who\">").expect("the page says who") + "id=\"who\">".len();
    body[start..].split('<').next().expect("text").to_owned()
}

#[tokio::test]
async fn two_apps_without_names_have_one_session_cookie() {
    let two = Two::new("same-name");
    for way in WAYS {
        let host = Host::new(
            way,
            two.shop().sessions(sessions(SHOP_KEY)),
            two.admin().sessions(sessions(SHOP_KEY)),
        );
        let (pair, header) = sign_in(&host, "/shop").await;
        assert!(pair.starts_with("__Host-session="), "{way:?}: {pair}");
        assert!(header.contains("; Path=/;"), "{way:?}: {header}");
        // With one name and one key, the other app accepts the session.
        assert_eq!(who(&host, "/admin", &pair).await, "ada", "{way:?}");
    }
}

#[tokio::test]
async fn an_own_name_and_key_keep_the_sessions_apart() {
    let two = Two::new("own-name");
    for way in WAYS {
        let host = Host::new(
            way,
            two.shop().sessions(sessions(SHOP_KEY).name("shop")),
            two.admin().sessions(sessions(ADMIN_KEY).name("admin")),
        );
        let (shop, header) = sign_in(&host, "/shop").await;
        assert!(shop.starts_with("__Host-shop="), "{way:?}: {shop}");
        assert!(header.contains("; Path=/;"), "{way:?}: {header}");
        let (admin, _) = sign_in(&host, "/admin").await;
        assert!(admin.starts_with("__Host-admin="), "{way:?}: {admin}");
        let both = format!("{shop}; {admin}");
        assert_eq!(who(&host, "/shop", &both).await, "ada", "{way:?}");
        assert_eq!(who(&host, "/admin", &both).await, "ada", "{way:?}");
        assert_eq!(who(&host, "/admin", &shop).await, "nobody", "{way:?}");
        assert_eq!(who(&host, "/shop", &admin).await, "nobody", "{way:?}");
    }
}

#[tokio::test]
async fn the_session_of_the_other_app_stops_the_cache_of_a_page() {
    let two = Two::new("cache");
    let host = Host::new(
        Way::OneProgram,
        two.shop().sessions(sessions(SHOP_KEY).name("shop")),
        two.admin().sessions(sessions(ADMIN_KEY).name("admin")),
    );
    let (_, headers, _) = host.get("/shop/").await;
    assert_ne!(text(&headers, CACHE_CONTROL), "no-store");
    let (admin, _) = sign_in(&host, "/admin").await;
    let (_, headers, _) = host
        .ask(Method::GET, "/shop/", &[(COOKIE.as_str(), &admin)])
        .await;
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
}

#[tokio::test]
async fn an_app_without_sessions_removes_the_cookie_of_the_default_name() {
    let app = App::new().route("/out", |request: PageRequest| async move {
        let cookie = request.end_session();
        PageResult::from(view! { <p>"Signed out"</p> }).cookie(cookie)
    });
    let host = Host::new(Way::OneProgram, app, App::new());
    let (_, headers, _) = host.get("/shop/out").await;
    let cookie = text(&headers, SET_COOKIE);
    assert!(cookie.starts_with("__Host-session=;"), "{cookie}");
}

#[tokio::test]
async fn links_and_redirects_of_an_app_stay_in_the_app() {
    let two = Two::new("links");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        let (_, _, body) = host.get("/shop/links").await;
        assert!(body.contains("id=\"own\" href=\"/shop/admin/\""), "{body}");
        assert!(body.contains("id=\"other\" href=\"/admin/\""), "{body}");
        let (_, headers, _) = host.get("/shop/to-other").await;
        assert_eq!(text(&headers, LOCATION), "/shop/admin/", "{way:?}");
        let (_, headers, _) = host.get("/shop/leave").await;
        assert_eq!(
            text(&headers, LOCATION),
            "https://example.com/admin/",
            "{way:?}"
        );
    }
}

#[tokio::test]
async fn the_root_of_the_host_needs_its_own_robots_txt() {
    let two = Two::new("robots");
    let apps = || {
        (
            two.shop().base_path_nested("/shop").into_router(),
            two.admin()
                .site(guide::site::site())
                .base_path_nested("/admin")
                .into_router(),
        )
    };
    let (shop, admin) = apps();
    let host = Host::One(shop.merge(admin));
    assert_eq!(host.get("/robots.txt").await.0, StatusCode::NOT_FOUND);
    let (status, _, body) = host.get("/admin/robots.txt").await;
    assert_eq!(status, StatusCode::OK);
    // The rules are written as given, without the prefix.
    assert!(body.contains("Disallow: /search\n"), "{body}");

    let (shop, admin) = apps();
    let router = Router::new()
        .route("/robots.txt", get(|| async { "User-agent: *\n" }))
        .merge(shop)
        .merge(admin);
    let host = Host::One(router);
    let (status, _, body) = host.get("/robots.txt").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "User-agent: *\n"));
    assert_eq!(host.get("/shop/").await.0, StatusCode::OK);
}

/// A form post passes the origin check through each way, with the headers that
/// the guide names.
#[tokio::test]
async fn a_form_post_passes_the_origin_check() {
    let two = Two::new("post");
    for way in WAYS {
        let host = Host::new(way, two.shop(), two.admin());
        let post = |headers: &'static [(&str, &str)]| {
            let mut all = vec![("content-type", "application/x-www-form-urlencoded")];
            all.extend_from_slice(headers);
            let host = &host;
            async move { host.ask(Method::POST, "/shop/send", &all).await.0 }
        };
        let browser = post(&[
            ("origin", "https://example.com"),
            ("sec-fetch-site", "same-origin"),
        ]);
        assert_eq!(browser.await, StatusCode::OK, "{way:?}");
        let kept_host = post(&[("origin", "https://example.com"), ("host", "example.com")]);
        assert_eq!(kept_host.await, StatusCode::OK, "{way:?}");
        let other_host = post(&[("origin", "https://example.com"), ("host", "shop:3000")]);
        assert_eq!(other_host.await, StatusCode::FORBIDDEN, "{way:?}");
    }
}

/// The prefix of an app, for a layout that takes only the page (ADR 0040).
const BASE: &str = "/shop";

fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/></head>
            <body><a href=join_base_path(BASE, "/cart")>"Cart"</a>{page}</body>
        </html>
    }
}

#[tokio::test]
async fn a_layout_writes_the_prefix_with_join_base_path() {
    let app = || {
        App::new().layout(layout).route("/", |_| async {
            view! { <p>"Home"</p> }
        })
    };
    for way in WAYS {
        let host = Host::new(way, app(), App::new());
        let (_, _, body) = host.get("/shop/").await;
        assert!(body.contains("href=\"/shop/cart\""), "{way:?}: {body}");
    }
}

/// The guide says not to use `Router::nest`, and that a wrong pair of proxy and
/// call gives a 404.
#[tokio::test]
async fn the_wrong_ways_to_join_the_apps_give_404() {
    let two = Two::new("wrong");
    let nested = Router::new().nest("/shop", two.shop().base_path("/shop").into_router());
    assert_eq!(
        Host::One(nested).get("/shop/").await.0,
        StatusCode::NOT_FOUND
    );
    // The program expects a front that takes the prefix away, but it does not.
    let forwarded = two.shop().base_path("/shop").into_router();
    let (status, _, _) = Host::One(forwarded).get("/shop/counter").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The program expects the path as it is, but the front takes it away.
    let stripped = two.shop().base_path_nested("/shop").into_router();
    let (status, _, _) = Host::One(stripped).get("/counter").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
