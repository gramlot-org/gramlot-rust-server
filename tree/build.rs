// Use the same composed grammars and container names as the browser's GramlotBuilder.
// The crate carries tree.json: the vocabulary of the Gramlot core release with the same
// MAJOR.MINOR. With GRAMLOT_JS, Node.js reads the vocabulary from that core instead.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=GRAMLOT_JS");
    println!("cargo:rerun-if-env-changed=GRAMLOT_SITE_GRAMMARS");
    println!("cargo:rerun-if-changed=tree.json");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tree.json");
    let site_grammars = env::var_os("GRAMLOT_SITE_GRAMMARS").map(PathBuf::from);
    let Some(js) = env::var_os("GRAMLOT_JS").map(PathBuf::from) else {
        assert!(site_grammars.is_none(), "GRAMLOT_SITE_GRAMMARS needs GRAMLOT_JS");
        fs::copy("tree.json", output).expect("the crate carries tree.json");
        return;
    };
    if let Some(path) = &site_grammars {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    for path in [
        "../src/gramlot/collections",
        "src/builder",
        "package.json",
        "node_modules/@genrojs/builders/src",
    ] {
        println!("cargo:rerun-if-changed={}", js.join(path).display());
    }
    println!("cargo:rerun-if-changed=grammar.mjs");
    let status = Command::new("node")
        .arg("grammar.mjs")
        .arg(&js)
        .arg(output)
        .args(site_grammars)
        .status()
        .expect("Node.js is required to read the Gramlot builder vocabulary");
    assert!(status.success(), "could not export Gramlot component names");
}
