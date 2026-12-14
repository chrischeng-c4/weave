#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(surface_showcase::server::server()).await
}
