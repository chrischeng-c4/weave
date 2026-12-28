use weave::{App, View};

fn bad_layout(page: View, _extra: u32) -> View {
    page
}

fn main() {
    let _ = App::new().layout_with(bad_layout);
}
