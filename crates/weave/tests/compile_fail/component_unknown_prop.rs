use weave::{View, component, view};

#[component]
fn Card(title: String) -> View {
    view! { <p>{title}</p> }
}

fn main() {
    let _ = view! { <Card title="one" color="red"/> };
}
