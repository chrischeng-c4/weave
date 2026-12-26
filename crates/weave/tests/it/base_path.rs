//! The home page of an app below a base path: ADR 0010, decision 6.

use super::*;

/// The paths of the home page that a redirect or a link can name.
const HOMES: [&str; 3] = ["/", "/?x", "/#x"];

/// The home page says which query it got. `/go?to=…` redirects, and `/link?to=…`
/// shows the `href` of the same path.
fn app() -> App {
    App::new()
        .route("/", |request: PageRequest| async move {
            let query = match request.query("x") {
                Some(_) => "with x",
                None => "without x",
            };
            view! { <p id="home">{query}</p> }
        })
        .route("/go", |request: PageRequest| async move {
            PageResult::Redirect(target(&request))
        })
        .route("/link", |request: PageRequest| async move {
            let href = request.href(&target(&request));
            view! { <a href=href>"home"</a> }
        })
}

fn target(request: &PageRequest) -> String {
    match request.query("to") {
        Some("query") => "/?x",
        Some("fragment") => "/#x",
        _ => "/",
    }
    .to_owned()
}

const TARGETS: [(&str, &str); 3] = [("root", "/"), ("query", "/?x"), ("fragment", "/#x")];

/// What a browser asks for: the address without its fragment.
fn asked(address: &str) -> &str {
    address
        .split('#')
        .next()
        .expect("split gives a first piece")
}

async fn shows_home(app: App, path: &str, query: &str) {
    let (status, body) = get_from(app, path).await;
    assert_eq!(status, StatusCode::OK, "{path}");
    assert!(
        body.contains(&format!("<p id=\"home\">{query}</p>")),
        "{path}: {body}"
    );
}

#[tokio::test]
async fn a_nested_base_path_serves_the_home_page_with_and_without_a_slash() {
    let nested = || app().base_path_nested("/team");
    for path in ["/team", "/team/"] {
        shows_home(nested(), path, "without x").await;
    }
    for path in ["/team?x", "/team/?x"] {
        shows_home(nested(), path, "with x").await;
    }
}

#[tokio::test]
async fn a_redirect_home_reaches_it_under_a_nested_base_path() {
    let nested = || app().base_path_nested("/team");
    for (name, path) in TARGETS {
        let (status, headers, _) = send(nested(), &format!("/team/go?to={name}")).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{path}");
        let location = text(&headers, LOCATION);
        assert_eq!(location, format!("/team{path}"));
        let query = if name == "query" {
            "with x"
        } else {
            "without x"
        };
        shows_home(nested(), asked(location), query).await;
    }
}

#[tokio::test]
async fn a_redirect_home_reaches_it_behind_a_proxy_that_strips_the_prefix() {
    let behind = || app().base_path("/team");
    for (name, path) in TARGETS {
        let (status, headers, _) = send(behind(), &format!("/go?to={name}")).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{path}");
        let location = text(&headers, LOCATION);
        assert_eq!(location, format!("/team{path}"));
        // The proxy takes the prefix away and keeps the rest.
        let forwarded = asked(location)
            .strip_prefix("/team")
            .expect("the address is below the prefix");
        let query = if name == "query" {
            "with x"
        } else {
            "without x"
        };
        shows_home(behind(), forwarded, query).await;
    }
}

#[tokio::test]
async fn a_link_home_has_the_address_of_a_redirect_home() {
    for (name, path) in TARGETS {
        let (_, body) = get_from(app().base_path("/team"), &format!("/link?to={name}")).await;
        assert!(body.contains(&format!("href=\"/team{path}\"")), "{body}");
    }
}

#[test]
fn join_base_path_keeps_the_slash_of_the_home_page() {
    for base in ["/team", "team/"] {
        for path in HOMES {
            assert_eq!(weave::join_base_path(base, path), format!("/team{path}"));
        }
    }
}

/// The scripts compare it with the path of an address, which a browser encodes.
#[tokio::test]
async fn the_base_path_in_the_page_is_written_as_in_an_address() {
    for (prefix, written) in [
        ("/café", "/caf%C3%A9"),
        ("/caf%C3%A9", "/caf%C3%A9"),
        ("/a^b`c", "/a%5Eb%60c"),
        ("/it's(1)[2]|~", "/it's(1)[2]|~"),
    ] {
        let app = App::new()
            .base_path(prefix)
            .route("/", |_: PageRequest| async {
                view! { <html><head></head><body></body></html> }
            });
        let (_, body) = get_from(app, "/").await;
        let meta = format!("<meta name=\"weave-base-path\" content=\"{written}\">");
        assert!(body.contains(&meta), "{body}");
    }
}
