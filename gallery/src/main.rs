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
    let router = gramlot_rust_server::router_with_wrappers(&runtime, gallery::pages())?;
    let port: u16 = env::var("PORT").unwrap_or_else(|_| "8049".into()).parse()?;
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = TcpListener::bind((host.as_str(), port)).await?;
    println!("Gramlot Rust gallery: http://{}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gramlot_rust_server::recipe::source;

    #[test]
    fn native_shell_and_canonical_lessons() {
        let pages = gallery::pages();
        for (page, _, _) in &pages {
            assert!(!page.path.contains("/pages/"), "{}", page.path);
            assert!(!page.path.ends_with("/catalogue"), "{}", page.path);
        }
        let route = |path: &str| pages.iter().find(|(page, _, _)| page.path == path).unwrap();
        for path in ["/", "/gallery/", "/chart_gallery/", "/advanced_gallery/"] {
            let (page, _, wrappers) = route(path);
            assert!(wrappers.is_empty());
            let bag = source((page.main)()).unwrap();
            assert!(bag.get_node("framePane_0.center").is_some(), "{path}");
        }
        let (page, _, wrappers) = route("/gallery/00-html_svg/03-svg/03-canvas_svg");
        assert_eq!(
            wrappers.iter().map(|w| w.name).collect::<Vec<_>>(),
            ["data", "gallery"]
        );
        let bare = source((page.main)()).unwrap();
        assert!(bare.get_node("canvasSvg_0").is_some());
        let wrapped = wrappers
            .iter()
            .rev()
            .fold((page.main)(), |nodes, w| (w.build)(nodes));
        let full = source(wrapped).unwrap();
        assert!(full.get_node("div_0").is_some());
    }
}
