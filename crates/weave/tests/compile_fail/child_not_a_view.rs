use weave::view;

struct Thing;

fn main() {
    let _ = view! { <p>{Thing}</p> };
}
