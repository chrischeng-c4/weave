//! Components: functions that a page uses as tags. They render on the server
//! and send no JavaScript.

use weave::{View, component, view};

// The card brings its own styles (ADR 0023).
weave::styles!(style, "card.css");

/// A box with a title and a link.
#[component]
pub fn Card(title: String, href: String, children: View) -> View {
    view! {
        <section class=style::card>
            <h2><a href=href>{title}</a></h2>
            {children}
        </section>
    }
}
