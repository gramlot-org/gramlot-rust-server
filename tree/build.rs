// Use the same composed grammars and container names as the browser's XML reader.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=GRAMLOT_JS");
    println!("cargo:rerun-if-env-changed=GRAMLOT_SITE_GRAMMARS");
    let site_grammars = env::var_os("GRAMLOT_SITE_GRAMMARS").map(PathBuf::from);
    if let Some(path) = &site_grammars {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let js = env::var_os("GRAMLOT_JS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../gramlot/js"));
    for path in [
        "../src/gramlot/collections",
        "src/builder",
        "package.json",
        "node_modules/@genrojs/builders/src",
    ] {
        println!("cargo:rerun-if-changed={}", js.join(path).display());
    }
    println!("cargo:rerun-if-changed=grammar.mjs");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tree.json");
    let status = Command::new("node")
        .arg("grammar.mjs")
        .arg(&js)
        .arg(output)
        .args(site_grammars)
        .status()
        .expect("Node.js is required to read the Gramlot builder vocabulary");
    assert!(status.success(), "could not export Gramlot component names");
}
