use gramlot_rust_server::{
    kw,
    recipe::{recipe, Pane},
};

fn main() {
    let mut page = Vec::new();
    page.textBoxArea(kw! { rows: 3, live: "^editing", id: "notes", value: "^notes" });
    println!("{}", recipe(page));
}
