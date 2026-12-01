//! A text field that filters a list in the browser.

use weave::{View, island, signal, view};

#[island]
pub fn Filter(topics: Vec<String>, initial: String) -> View {
    let (query, set_query) = signal(initial.clone());
    let total = topics.len();
    let matches = move || {
        let query = query.get().to_lowercase();
        let found: Vec<&str> = topics
            .iter()
            .filter(|topic| topic.to_lowercase().contains(&query))
            .map(String::as_str)
            .collect();
        format!("{} of {total}: {}", found.len(), found.join(", "))
    };
    view! {
        <label>
            "Filter the topics: "
            <input
                id="filter"
                type="text"
                value=initial
                on:input=move |event| set_query.set(event.target_value().unwrap_or_default())
            />
        </label>
        <p id="matches">{matches}</p>
    }
}
