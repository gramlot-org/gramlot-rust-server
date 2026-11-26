use std::{env, path::PathBuf};
use tokio::net::TcpListener;

mod gallery {
    include!(concat!(
        env!("GRAMLOT_EXAMPLES"),
        "/src/gramlot_examples/gallery/page.rs"
    ));
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected prepared runtime.json")?,
    );
    let router = gramlot_rust_server::router(&runtime, gallery::pages())?;
    let port: u16 = env::var("PORT").unwrap_or_else(|_| "8049".into()).parse()?;
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Gramlot Rust gallery: http://{}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}
