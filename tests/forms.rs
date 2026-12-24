use gramlot_rust_server::recipe::{el, source, SourceReference};

#[cfg(feature = "tree")]
#[test]
fn native_forms_match_python_source() {
    use gramlot_rust_server::{bag::encode_field, kw, recipe::Pane};
    use serde_json::Value;
    let mut page = Vec::new();
    let mut p = page.div(kw! {datapath:"app"});
    p.frameForm(kw! {frameCode:"test",datapath:".edit",store:"memory"})
        .record()
        .textbox(kw! {value:"^.name"});
    let mut grid = p.grid(kw! {storepath:".rows",rowMode:"attributes"});
    grid.fsStore(kw! {folders:"docs",_onStart:true});
    grid.linkedForm(kw! {frameCode:"doc",datapath:".form",store:"document"});
    let bag = source(page).unwrap();
    let wire = encode_field(&genro_bag::Value::Bag(bag)).unwrap();
    let decoded: Value = serde_json::Deserializer::from_str(wire.as_str().unwrap())
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    // Python GramlotBuilder 78c8de26, same calls. Collection descriptors are tested separately.
    let expected: Vec<Value> = serde_json::from_str(include_str!("fixtures/forms.json")).unwrap();
    let rows = decoded["rows"].as_array().unwrap();
    assert_eq!(rows.len(), expected.len());
    for (i, (row, reference)) in rows.iter().zip(expected).enumerate() {
        let mut actual = row.clone();
        actual[4].as_object_mut().unwrap().remove("_meta");
        assert_eq!(actual, reference, "Source row {i}");
    }
}

#[test]
fn linked_rpc_panel_uses_existing_grid() {
    let target = SourceReference::new();
    let form = el("linkedForm")
        .a("frameCode", "edit")
        .a("datapath", ".edit")
        .a("store", "rpc")
        .a("loadEvent", "onSelected")
        .a("formRoot", target.node_attr())
        .a("toolbar", "")
        .a("loadMethod", "load")
        .a("saveMethod", "save")
        .a("deleteMethod", "remove");
    let bag = source(vec![
        el("div").reference(&target),
        el("grid").a("nodeId", "rows").c(form),
    ])
    .unwrap();
    let store = bag.get_node("div_0.framePane_0.formStore").unwrap();
    for (key, value) in [
        ("handler", "rpc"),
        ("parentStore", "rows"),
        ("saveMethod", "save"),
        ("loadMethod", "load"),
        ("deleteMethod", "remove"),
    ] {
        assert_eq!(store.attrs[key], genro_bag::Value::from(value));
    }
    assert_eq!(
        bag.get_node("grid_0").unwrap().attrs["selfsubscribe_onSelectedRow"],
        genro_bag::Value::from("gramlot_form.formStoreSelected")
    );
}

#[test]
fn record_store_keeps_zero_key() {
    let bag = source(vec![el("frameForm")
        .a("frameCode", "edit")
        .a("datapath", ".edit")
        .a("store", "record")
        .a("table", "app.people")
        .a("store_startKey", 0)
        .a("toolbar", "")])
    .unwrap();
    let store = bag.get_node("framePane_0.formStore").unwrap();
    assert_eq!(store.attrs["table"], genro_bag::Value::from("app.people"));
    assert_eq!(
        gramlot_rust_server::bag::encode_field(&store.attrs["startKey"]).unwrap(),
        serde_json::json!(0)
    );
}

#[test]
fn invalid_contracts_are_rejected() {
    let linked = || {
        el("linkedForm")
            .a("frameCode", "edit")
            .a("datapath", ".edit")
    };
    for invalid in [
        el("div").c(el("formStore")
            .a("handler", "unknown")
            .a("storeType", "Item")),
        el("grid").c(el("fsStore").a("folders", "docs")),
        el("div").c(linked().a("store", "memory")),
        el("grid").c(linked().a("store", "record")),
        el("grid").c(linked().a("store", "rpc")),
        el("grid").c(linked()
            .a("store", "rpc")
            .a("loadMethod", "a.b")
            .a("saveMethod", "save")
            .a("deleteMethod", "delete")),
        el("grid").c(linked()
            .a("store", "memory")
            .a("dialog_beforeClose", "other")),
        el("grid")
            .a("connect_ondblclick", "other")
            .c(linked().a("store", "memory")),
        el("grid").c(linked().a("store", "memory").a("toolbar", "bad")),
    ] {
        assert!(source(vec![invalid]).is_err());
    }
}

#[test]
fn linked_palette_keeps_the_form_store_close_guard() {
    let form = el("linkedForm")
        .a("frameCode", "edit")
        .a("datapath", ".edit")
        .a("store", "memory")
        .a("handlerType", "palette")
        .a("palette_title", "Edit row")
        .a("toolbar", "");
    let bag = source(vec![el("grid").a("nodeId", "rows").c(form)]).unwrap();
    let palette = bag.get_node("floatingPane_0").unwrap();
    assert_eq!(palette.attrs["title"], genro_bag::Value::from("Edit row"));
    assert_eq!(
        palette.attrs["open"],
        genro_bag::Value::from("^.controller.open")
    );
    assert_eq!(
        palette.attrs["beforeClose"],
        genro_bag::Value::from("gramlot_form.formStoreBeforeClose")
    );
}
