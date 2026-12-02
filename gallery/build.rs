use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GRAMLOT_GALLERY_CATALOG");
    let catalog =
        PathBuf::from(env::var_os("GRAMLOT_GALLERY_CATALOG").expect("prepare the gallery first"));
    println!(
        "cargo:rustc-env=GRAMLOT_ORDER_SOURCE={}",
        catalog.with_file_name("order.tytx").display()
    );
}
