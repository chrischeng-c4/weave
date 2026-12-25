//! The live feed of the shell. A soft navigation leaves the shell, so the
//! island keeps its stream from page to page.

use weave::{View, event_source, island, signal, view};

#[island]
pub fn Feed(user: String) -> View {
    let (last, set_last) = signal("connecting".to_owned());
    // The base path is added, and the unmount closes the stream.
    // The route refuses another user. A real app puts an ID here that needs no
    // encoding in an address, or encodes it.
    event_source(&format!("/feed?user={user}")).on("message", move |event| {
        set_last.set(event.data().to_owned())
    });
    view! {
        <p id="feed">"Live feed: " {last}</p>
    }
}
