use weave::{App, PageRequest, View};

async fn async_layout(page: View, _request: &PageRequest) -> View {
    page
}

fn main() {
    let _ = App::new().layout_with(async_layout);
}
