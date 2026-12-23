// Test-only application. The fixed path is relative to the test's temporary directory.
// Storage belongs to these page RPCs, not to the adapter.
use gramlot_rust_server::{
    bag::{encode_field, read_bag, DataValue},
    recipe::{el, El},
    router, Endpoint, Page, PageState,
};
use serde_json::{json, Value};
use std::{fs, path::Path};

const FILE: &str = "ticket.tytx";
fn page() -> Vec<El> {
    vec![el("div").a("datapath", "app").c(el("grid")
        .a("storepath", ".rows")
        .a("rowMode", "attributes")
        .c(el("linkedForm")
            .a("frameCode", "ticket")
            .a("datapath", ".edit")
            .a("store", "rpc")
            .a("loadMethod", "loadTicket")
            .a("saveMethod", "saveTicket")
            .a("deleteMethod", "deleteTicket")
            .c(el("record").c(el("textbox").a("value", "^.title")))))]
}
fn key(p: &Value) -> Result<(), String> {
    if p["pkey"] != json!(0) || !Path::new(FILE).is_file() {
        return Err("Unknown key".into());
    }
    Ok(())
}
fn load(_: &PageState, p: &Value) -> Result<DataValue, String> {
    key(p)?;
    DataValue::try_from(read_bag(
        &fs::read_to_string(FILE).map_err(|e| e.to_string())?,
    )?)
}
fn save(_: &PageState, p: &Value) -> Result<DataValue, String> {
    if p["pkey"] == "*newrecord*" {
        if Path::new(FILE).exists() {
            return Err("Already exists".into());
        }
    } else {
        key(p)?;
    }
    let data = read_bag(p["data"].as_str().ok_or("Missing Bag")?)?;
    let encoded = encode_field(&genro_bag::Value::Bag(data))?;
    fs::write(FILE, encoded.as_str().ok_or("Expected Bag")?).map_err(|e| e.to_string())?;
    Ok(json!({"pkey":0}).into())
}
fn delete(_: &PageState, p: &Value) -> Result<DataValue, String> {
    key(p)?;
    fs::remove_file(FILE).map_err(|e| e.to_string())?;
    Ok(json!({"deleted":1}).into())
}
static RPC: [Endpoint; 3] = [
    Endpoint::new("loadTicket", load),
    Endpoint::new("saveTicket", save),
    Endpoint::new("deleteTicket", delete),
];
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
