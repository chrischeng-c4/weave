//! What search engines see. `main.rs` gives it to the app.

use weave::{Robots, Site, Sitemap, SitemapEntry};

/// The pages of the catch-all route that the menu links to.
async fn docs() -> Result<Vec<SitemapEntry>, String> {
    let pages = ["/docs/intro", "/docs/routing/catch-all"];
    Ok(pages.into_iter().map(SitemapEntry::new).collect())
}

pub fn site() -> Site {
    // The public URL of the site. It never comes from a request.
    Site::new("https://example.com")
        .expect("the URL is an origin")
        .name("Weave guide")
        .title_template("%s - Weave guide")
        .sitemap(
            Sitemap::new()
                .static_pages()
                .exclude(&[
                    "/account",
                    "/canvas",
                    "/controls",
                    "/fail",
                    "/old",
                    "/progress",
                    "/search",
                    "/slow",
                ])
                .entries(docs),
        )
        .robots(Robots::new().disallow("/search"))
}
