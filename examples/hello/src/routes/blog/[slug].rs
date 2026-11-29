//! `/blog/{slug}`: a page with a path parameter.

use weave::{PageRequest, PageResult, view};

pub async fn page(request: PageRequest) -> PageResult {
    let Some(slug) = request.param("slug") else {
        return PageResult::NotFound;
    };
    let slug = slug.to_owned();
    view! {
        <article>
            <h1>"Post: " {slug}</h1>
            <p>"The text of this heading comes from the URL. It is escaped."</p>
        </article>
    }
    .into()
}
