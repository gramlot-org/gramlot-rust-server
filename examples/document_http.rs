//! Loopback-only test page. Run via tests/document_http.py in a fresh directory.
use gramlot_rust_server::{
    document_store::DocumentStore,
    recipe::{el, El},
    router, Endpoint, Page,
};
use std::{path::Path, sync::LazyLock};

static STORE: LazyLock<DocumentStore> = LazyLock::new(|| {
    DocumentStore::new(
        Path::new("docs"),
        "tickets",
        std::env::args().nth(1).as_deref() == Some("write"),
    )
    .unwrap()
});
static RPC: [Endpoint; 4] = [
    Endpoint::new("getFileSystemSelection", |_, p| {
        STORE.get_file_system_selection(p)
    }),
    Endpoint::new("getSiteDocument", |_, p| STORE.get_site_document(p)),
    Endpoint::new("saveSiteDocument", |_, p| STORE.save_site_document(p)),
    Endpoint::new("deleteFileRows", |_, p| STORE.delete_file_rows(p)),
];
fn page() -> Vec<El> {
    vec![el("div").a("datapath", "app").c(el("grid")
        .a("storepath", ".rows")
        .a("rowMode", "attributes")
        .c(el("fsStore")
            .a("folders", "tickets")
            .a("columns", "title,date"))
        .c(el("linkedForm")
            .a("frameCode", "ticket")
            .a("datapath", ".edit")
            .a("store", "document")
            .c(el("record").c(el("textbox").a("value", "^.title")))))]
}
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = router(
        Path::new("runtime.json"),
        vec![Page {
            path: "/tickets",
            title: "Tickets".into(),
            main: page,
            data: None,
            sources: &[],
            endpoints: &RPC,
            uploads: &[],
        }],
    )?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    println!("{}", listener.local_addr()?);
    axum::serve(listener, app).await
}
