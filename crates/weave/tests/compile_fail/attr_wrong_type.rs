use weave::view;

fn main() {
    let value = vec![1];
    let _ = view! { <p title=value>"text"</p> };
}
