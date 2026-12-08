use weave::{View, component, view};

#[component]
fn Card(title: String, note: String) -> View {
    view! { <p title=note>{title}</p> }
}

fn main() {
    let _ = view! { <Card title="one"/> };
}
