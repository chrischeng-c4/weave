//! A line that shows when a newer version of the app is there (ADR 0026, M6).

use weave::{View, island, new_version, show, view};

#[island]
pub fn NewVersion() -> View {
    let new = new_version();
    view! {
        <aside>
            {show(
                move || new.get(),
                || view! {
                    <p role="status">
                        <span id="new">"A new version is there"</span>
                        " "
                        // The empty address is the one of the page: it loads again.
                        <a id="reload" href="">"Reload"</a>
                    </p>
                },
                (),
            )}
        </aside>
    }
}
