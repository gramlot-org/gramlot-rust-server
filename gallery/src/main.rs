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
    let router = gramlot_rust_server::router_with_stores(&runtime, gallery::pages())?;
    let port: u16 = env::var("PORT").unwrap_or_else(|_| "8049".into()).parse()?;
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = TcpListener::bind((host.as_str(), port)).await?;
    println!("Gramlot Rust gallery: http://{}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}
