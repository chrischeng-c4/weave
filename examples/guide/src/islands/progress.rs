//! The progress of a job, from an event stream (`event_source`).

use weave::{View, event_source, island, signal, view};

#[island]
pub fn JobProgress(url: String) -> View {
    let (done, set_done) = signal(0u32);
    let (status, set_status) = signal("Working".to_owned());
    let feed = event_source(&url).on("message", move |event| {
        if let Ok(step) = event.json::<u32>() {
            set_done.set(step);
        }
    });
    // The job is over, so the source is closed: the browser would connect again.
    let source = feed.clone();
    let feed = feed.on("done", move |event| {
        source.close();
        set_status.set(event.data().to_owned());
    });
    view! {
        <progress id="job-bar" max="5" value={done}></progress>
        <p id="job-status">{status}</p>
        <button id="job-again" on:click=move |_| {
            set_done.set(0);
            set_status.set("Working".to_owned());
            feed.reopen();
        }>"Start again"</button>
    }
}
