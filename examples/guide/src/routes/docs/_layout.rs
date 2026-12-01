//! The layout of the pages below `/docs`. The root layout wraps it.

use weave::{View, view};

pub fn layout(page: View) -> View {
    view! {
        <div class="docs">
            <aside id="docs-nav">
                <a href="/docs/intro">"Intro"</a>
                <br/>
                <a href="/docs/routing/catch-all">"Catch-all"</a>
            </aside>
            <article>{page}</article>
        </div>
    }
}
