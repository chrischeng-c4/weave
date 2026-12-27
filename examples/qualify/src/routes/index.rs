//! `/`: a link to each page.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <main>
            <h1>"Qualify"</h1>
            <p>"Pages to check weave in a browser."</p>
            <ul class="pages">
                <li><a href="/cookies">"Cookies"</a></li>
                <li><a href="/list">"List"</a></li>
                <li><a href="/stream">"Stream"</a></li>
                <li><a href="/form">"Form"</a></li>
                <li><a href="/upload">"Upload"</a></li>
                <li><a href="/version">"Version"</a></li>
            </ul>
        </main>
    }
}
