use gramlot_rust_server::{
    kw,
    recipe::{source, Pane},
    source::write_source,
};

fn main() {
    let mut page = Vec::new();
    page.textBoxArea(kw! { rows: 3, live: "^editing", id: "notes", value: "^notes" });
    print!("{}", write_source(&source(page).unwrap()).unwrap());
}
