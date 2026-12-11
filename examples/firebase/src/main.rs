//! The server of the example app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(firebase::app().merge(firebase::api::router())).await
}
