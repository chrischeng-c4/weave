//! The SEO helpers of issue #72: Open Graph details, JSON-LD escaping, the
//! sitemap index, `robots.txt` groups and the `noindex` and tracking redirects.

use axum::http::header::{CACHE_CONTROL, LOCATION};
use axum::http::{HeaderName, StatusCode};
use axum::response::IntoResponse;
use weave::{
    App, Head, HeadProps, Metadata, PageRequest, PageResult, Robots, Sitemap, SitemapEntry,
    SitemapIndex, escape_json_ld, view,
};

use super::{get_from, send, site, text};

const ROBOTS_TAG: &str = "x-robots-tag";

fn page_with(metadata: Metadata) -> App {
    App::new()
        .layout(super::document)
        .route("/", move |_request: PageRequest| {
            let metadata = metadata.clone();
            async move { PageResult::from(view! { <p>"Taipei"</p> }).meta(metadata) }
        })
        .site(site())
}

#[tokio::test]
async fn open_graph_locale_and_image_details_are_written() {
    let metadata = Metadata::new("Taipei")
        .locale("zh_TW")
        .locale_alternate("en_US")
        .locale_alternate("ja_JP")
        .image("/share/taipei.png")
        .image_size(1200, 630)
        .image_alt("A \"map\" of <Taipei> & more");
    let (status, body) = get_from(page_with(metadata), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("<meta property=\"og:locale\" content=\"zh_TW\">"),
        "{body}"
    );
    assert_eq!(body.matches("og:locale:alternate").count(), 2, "{body}");
    assert!(
        body.contains("<meta property=\"og:locale:alternate\" content=\"en_US\">"),
        "{body}"
    );
    assert!(
        body.contains("<meta property=\"og:locale:alternate\" content=\"ja_JP\">"),
        "{body}"
    );
    assert!(
        body.contains("<meta property=\"og:image:width\" content=\"1200\">"),
        "{body}"
    );
    assert!(
        body.contains("<meta property=\"og:image:height\" content=\"630\">"),
        "{body}"
    );
    assert!(
        body.contains(
            "<meta property=\"og:image:alt\" \
             content=\"A &quot;map&quot; of &lt;Taipei&gt; &amp; more\">"
        ),
        "{body}"
    );
    assert!(!body.contains("<Taipei>"), "{body}");
}

#[tokio::test]
async fn image_details_need_an_image_and_locale_needs_a_value() {
    let (_, body) = get_from(
        page_with(Metadata::new("Taipei").image_size(10, 20).image_alt("alt")),
        "/",
    )
    .await;
    assert!(!body.contains("og:image:width"), "{body}");
    assert!(!body.contains("og:image:height"), "{body}");
    assert!(!body.contains("og:image:alt"), "{body}");
    assert!(!body.contains("og:image\""), "{body}");

    let (_, body) = get_from(page_with(Metadata::new("Taipei")), "/").await;
    assert!(!body.contains("og:locale"), "{body}");
    assert!(!body.contains("og:image"), "{body}");
}

#[tokio::test]
async fn locale_value_is_escaped() {
    let metadata = Metadata::new("Taipei").locale("zh\"><script>");
    let (_, body) = get_from(page_with(metadata), "/").await;
    assert!(!body.contains("<script>"), "{body}");
    assert!(
        body.contains("content=\"zh&quot;&gt;&lt;script&gt;\""),
        "{body}"
    );
}

#[test]
fn escape_json_ld_stops_a_script_breakout() {
    let json = r#"{"name":"</script><script>alert(1)</script>","city":"台北"}"#;
    let escaped = escape_json_ld(json);
    assert!(!escaped.contains('<'), "{escaped}");
    assert_eq!(
        escaped,
        r#"{"name":"\u003c/script>\u003cscript>alert(1)\u003c/script>","city":"台北"}"#
    );
    assert_eq!(escape_json_ld("no markup"), "no markup");
}

#[tokio::test]
async fn json_ld_of_a_page_uses_the_same_escape() {
    let json = r#"{"name":"</script>"}"#;
    let (_, body) = get_from(page_with(Metadata::new("Taipei").json_ld(json)), "/").await;
    let escaped = escape_json_ld(json);
    assert!(body.contains(&escaped), "{body}");
    assert_eq!(
        body.matches("</script>").count(),
        body.matches("<script").count()
    );
}

#[test]
fn sitemap_index_lists_complete_urls() {
    let index = SitemapIndex::new()
        .sitemap("https://example.com/sitemap-a.xml")
        .sitemap_with_lastmod("https://example.com/b.xml?x=1&y=2", "2026-01-31");
    assert_eq!(
        index.to_xml(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n\
         <sitemap><loc>https://example.com/sitemap-a.xml</loc></sitemap>\n\
         <sitemap><loc>https://example.com/b.xml?x=1&amp;y=2</loc>\
         <lastmod>2026-01-31</lastmod></sitemap>\n\
         </sitemapindex>\n"
    );
}

#[test]
fn empty_sitemap_index_is_still_valid_xml() {
    assert_eq!(
        SitemapIndex::new().to_xml(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n\
         </sitemapindex>\n"
    );
}

#[test]
fn sitemap_index_skips_urls_that_are_not_complete() {
    let index = SitemapIndex::new()
        .sitemap("/relative.xml")
        .sitemap("//evil.example/x.xml")
        .sitemap("https://a.example/\n</loc><loc>https://evil.example/")
        .sitemap("https://a.example/ok.xml")
        .sitemap_with_lastmod("https://a.example/y.xml", "2026<x>");
    let xml = index.to_xml();
    assert!(!xml.contains("relative"), "{xml}");
    assert!(!xml.contains("evil.example"), "{xml}");
    assert!(xml.contains("<loc>https://a.example/ok.xml</loc>"), "{xml}");
    assert!(xml.contains("<lastmod>2026&lt;x&gt;</lastmod>"), "{xml}");
    assert_eq!(xml.matches("<sitemap>").count(), 2, "{xml}");
}

#[test]
fn sitemap_index_response_is_xml() {
    let response = SitemapIndex::new()
        .sitemap("https://example.com/a.xml")
        .into_response();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[axum::http::header::CONTENT_TYPE],
        "application/xml; charset=utf-8"
    );
}

fn robots_app(robots: Robots) -> App {
    App::new()
        .route("/{page}", |_request: PageRequest| async {
            PageResult::NotFound
        })
        .site(site().robots(robots))
}

#[tokio::test]
async fn robots_rules_before_a_user_agent_stay_in_the_star_group() {
    let (_, body) = get_from(robots_app(Robots::new()), "/robots.txt").await;
    assert_eq!(body, "User-agent: *\nDisallow:\n");

    let robots = Robots::new().disallow("/search").allow("/search/help");
    let (_, body) = get_from(robots_app(robots), "/robots.txt").await;
    assert_eq!(
        body,
        "User-agent: *\nDisallow: /search\nAllow: /search/help\n"
    );
}

#[tokio::test]
async fn robots_user_agent_groups_are_separate() {
    let robots = Robots::new()
        .disallow("/search")
        .user_agent("GPTBot")
        .disallow("/")
        .user_agent("Google-Extended")
        .allow("/public")
        .user_agent("*")
        .disallow("/private");
    let (status, body) = get_from(robots_app(robots), "/robots.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        "User-agent: *\nDisallow: /search\nDisallow: /private\n\n\
         User-agent: GPTBot\nDisallow: /\n\n\
         User-agent: Google-Extended\nAllow: /public\n"
    );
}

#[tokio::test]
async fn robots_group_without_rules_allows_everything() {
    let robots = Robots::new().user_agent("GPTBot");
    let (_, body) = get_from(robots_app(robots), "/robots.txt").await;
    assert_eq!(
        body,
        "User-agent: *\nDisallow:\n\nUser-agent: GPTBot\nDisallow:\n"
    );
}

#[tokio::test]
async fn robots_invalid_user_agent_drops_its_rules() {
    for agent in ["", "GPT Bot", "GPT\nBot", "GPTBot#x", "*/x", "a\u{0}b"] {
        let robots = Robots::new()
            .user_agent(agent)
            .disallow("/dropped-rule")
            .allow("/dropped-allow");
        let (_, body) = get_from(robots_app(robots), "/robots.txt").await;
        assert!(!body.contains("dropped"), "{agent:?}: {body}");
        assert!(!body.contains("GPT"), "{agent:?}: {body}");
        assert_eq!(body, "User-agent: *\nDisallow:\n", "{agent:?}");
    }
}

#[tokio::test]
async fn robots_user_agent_can_start_again_after_an_invalid_one() {
    let robots = Robots::new()
        .user_agent("bad agent")
        .disallow("/dropped")
        .user_agent("GPTBot")
        .disallow("/");
    let (_, body) = get_from(robots_app(robots), "/robots.txt").await;
    assert_eq!(
        body,
        "User-agent: *\nDisallow:\n\nUser-agent: GPTBot\nDisallow: /\n"
    );
}

#[tokio::test]
async fn robots_same_user_agent_reuses_its_group() {
    let robots = Robots::new()
        .user_agent("GPTBot")
        .disallow("/a")
        .user_agent("gptbot")
        .disallow("/b");
    let (_, body) = get_from(robots_app(robots), "/robots.txt").await;
    assert_eq!(
        body,
        "User-agent: *\nDisallow:\n\nUser-agent: GPTBot\nDisallow: /a\nDisallow: /b\n"
    );
}

#[tokio::test]
async fn robots_groups_keep_the_sitemap_line() {
    let robots = Robots::new().user_agent("GPTBot").disallow("/");
    let app = App::new()
        .route("/{page}", |_request: PageRequest| async {
            PageResult::NotFound
        })
        .site(site().robots(robots).sitemap(weave::Sitemap::new()));
    let (_, body) = get_from(app, "/robots.txt").await;
    assert_eq!(
        body,
        "User-agent: *\nDisallow:\n\nUser-agent: GPTBot\nDisallow: /\n\n\
         Sitemap: https://example.com/sitemap.xml\n"
    );
}

fn redirects() -> App {
    fn target(request: &PageRequest) -> String {
        request.query("to").unwrap_or_default().to_owned()
    }
    App::new()
        .route("/out", |request: PageRequest| async move {
            PageResult::tracking_redirect(target(&request))
        })
        .route("/forever", |request: PageRequest| async move {
            PageResult::tracking_redirect(target(&request)).permanent()
        })
}

#[tokio::test]
async fn tracking_redirect_is_302_and_not_cached() {
    let (status, headers, _) = send(
        redirects(),
        "/out?to=https%3A%2F%2Fpartner.example%2Fa%3Fb%3D1",
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(text(&headers, LOCATION), "https://partner.example/a?b=1");
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
    assert_eq!(
        text(&headers, HeaderName::from_static(ROBOTS_TAG)),
        "noindex, nofollow"
    );
}

#[tokio::test]
async fn tracking_redirect_stays_302_when_permanent() {
    let (status, headers, _) =
        send(redirects(), "/forever?to=https%3A%2F%2Fpartner.example%2F").await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
}

#[tokio::test]
async fn tracking_redirect_refuses_a_bad_target_without_a_header() {
    for to in [
        "%2Fdocs",
        "",
        "javascript%3Aalert(1)",
        "https%3A%2F%2Fpartner.example%0D%0Ax-injected%3A%20yes",
        "https%3A%2F%2Fpartner.example%0Ax",
        "https%3A%2F%2Fevil.example%5Cx",
        "https%3A%2F%2F",
        "https%3A%2F%2Fpartner.example%2F%00",
    ] {
        let (status, headers, _) = send(redirects(), &format!("/out?to={to}")).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{to}");
        assert!(!headers.contains_key(LOCATION), "{to}");
        assert!(!headers.contains_key("x-injected"), "{to}");
    }
}

#[tokio::test]
async fn header_helper_adds_noindex_to_a_page() {
    let app = App::new().route("/", |_request: PageRequest| async {
        PageResult::from(view! { <p>"Private"</p> }).noindex()
    });
    let (status, headers, body) = send(app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        text(&headers, HeaderName::from_static(ROBOTS_TAG)),
        "noindex, nofollow"
    );
    assert!(!body.contains("name=\"robots\""), "{body}");
}

#[tokio::test]
async fn locale_alternates_are_kept_by_language() {
    // Each language is one element; the same language written twice is one.
    let app = App::new()
        .layout(super::document)
        .route("/", |_request: PageRequest| async {
            PageResult::from(view! {
                <Head><meta property="og:locale:alternate" content="en_US"/></Head>
                <p>"Taipei"</p>
            })
            .meta(
                Metadata::new("Taipei")
                    .locale_alternate("en_US")
                    .locale_alternate("ja_JP"),
            )
        })
        .site(site());
    let (_, body) = get_from(app, "/").await;
    assert_eq!(body.matches("content=\"en_US\"").count(), 1, "{body}");
    assert_eq!(body.matches("content=\"ja_JP\"").count(), 1, "{body}");
}

#[test]
fn sitemap_index_encodes_the_location_once() {
    let index = SitemapIndex::new()
        .sitemap("https://example.com/台北 a.xml")
        .sitemap("https://example.com/%E5%8F%B0%E5%8C%97.xml")
        .sitemap("https://example.com/a?x=1&y=2");
    let xml = index.to_xml();
    assert!(
        xml.contains("<loc>https://example.com/%E5%8F%B0%E5%8C%97%20a.xml</loc>"),
        "{xml}"
    );
    // Text that is already encoded does not change: no `%25`.
    assert!(
        xml.contains("<loc>https://example.com/%E5%8F%B0%E5%8C%97.xml</loc>"),
        "{xml}"
    );
    assert!(!xml.contains("%25"), "{xml}");
    // The query is escaped for XML after it is encoded.
    assert!(
        xml.contains("<loc>https://example.com/a?x=1&amp;y=2</loc>"),
        "{xml}"
    );
}

#[test]
fn sitemap_index_drops_a_lastmod_with_control_characters_and_keeps_the_loc() {
    for date in ["2026-01-31\0", "2026-01-31\n<evil/>", "\r\n", "2026\t01"] {
        let xml = SitemapIndex::new()
            .sitemap_with_lastmod("https://a.example/x.xml", date)
            .to_xml();
        assert!(
            xml.contains("<sitemap><loc>https://a.example/x.xml</loc></sitemap>\n"),
            "{date:?}: {xml}"
        );
        assert!(!xml.contains("lastmod"), "{date:?}: {xml}");
        assert!(!xml.contains("evil"), "{date:?}: {xml}");
        assert!(!xml.contains('\0') && !xml.contains('\t'), "{date:?}");
    }
}

#[tokio::test]
async fn large_sitemap_index_output_is_unchanged() {
    async fn many() -> Result<Vec<SitemapEntry>, String> {
        Ok((0..50_001)
            .map(|n| SitemapEntry::new(format!("/p/{n}")))
            .collect())
    }
    let (status, body) =
        get_from(super::listed(Sitemap::new().entries(many)), "/sitemap.xml").await;
    assert_eq!(status, StatusCode::OK);
    let expected = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n\
        <sitemap><loc>https://example.com/sitemap.xml?page=1</loc></sitemap>\n\
        <sitemap><loc>https://example.com/sitemap.xml?page=2</loc></sitemap>\n\
        </sitemapindex>\n";
    assert_eq!(body, expected);
}
