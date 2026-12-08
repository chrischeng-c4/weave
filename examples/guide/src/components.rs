//! Components: functions that a page uses as tags. They render on the server
//! and send no JavaScript.

use weave::{View, component, view};

/// A box with a title and a link.
#[component]
pub fn Card(title: String, href: String, children: View) -> View {
    view! {
        <section class="card">
            <h2><a href=href>{title}</a></h2>
            {children}
        </section>
    }
}
