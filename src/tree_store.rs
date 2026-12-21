//! Native Source composition and portable branch values for Gramlot's browser TreeStore.
use crate::{
    bag::Bag,
    kw,
    recipe::{Child, Pane},
};
use genro_bag::{resolver::Resolver, Value};
use serde_json::json;

/// The browser binds this inert resolver to the owning tree store and endpoint.
///
/// The payload is the one of Python `TreeStoreResolver()` (gramlot core `src/gramlot/tree_store.py`):
/// every parameter of the resolver, defaults included, with the Python names.
pub fn branch() -> Value {
    const WIRE: &str = r#"::RSLV:{"resolver_module":"gramlot.tree_store","resolver_class":"TreeStoreResolver","args":[],"kwargs":{"cache_time":-1,"read_only":null,"retry_policy":null,"as_bag":null}}"#;
    Value::Resolver(Resolver::from_wire_string(WIRE).expect("static TreeStoreResolver descriptor"))
}

fn store<'a>(
    parent: &'a mut impl Pane,
    datapath: &str,
    method: &str,
    params: serde_json::Value,
) -> Child<'a> {
    let mut pane = parent.div(kw! {datapath:datapath});
    pane.dataSetter(kw! {destination_path:".store", value:Bag::default()});
    pane.dataController(
        kw! {func:"treeStoreMount", storeMethod:method, storeParams:params, _onBuilt:true},
    );
    pane
}

/// Display lazy records with their caption on a native tree.
pub fn tree_store(parent: &mut impl Pane, datapath: &str, method: &str, id: &str) {
    store(parent, datapath, method, json!({})).tree(kw! {
        id:id, storepath:".store", labelAttribute:"caption", hideValues:true
    });
}

/// Compose the same native tree, favorites, inspector and internal names as Kajenn.
pub fn relation_tree(parent: &mut impl Pane, datapath: &str, table: &str, id: &str) {
    let mut pane = store(parent, datapath, "relation_tree", json!({"table":table}));
    let key = format!("gramlot.relationTree.favorites.v1:{table}");
    pane.dataSetter(kw! {destination_path:".internalNames", value:false});
    pane.dataSetter(kw! {destination_path:".favorites", value:Bag::default()});
    pane.dataController(kw! {func:"treeFavoritesMount", favoriteKey:key.clone(), _onBuilt:true});
    let mut label = pane.html_label(kw! {});
    label.input(kw! {r#type:"checkbox",value:"^.internalNames"});
    label.span(kw! {}).set_text("Internal names");
    let mut tree = pane.tree(kw! {id:id,storepath:".store",hideValues:true,labelAttribute:"caption",
        selectedPath:"^.selection",internalNames:"^.internalNames",favorites:"^.favorites",favoritesLabel:"Favorites"});
    let mut actions = tree
        .rowActions(kw! {position:"end",actionState:"treeFavoriteActionState",state:"^.favorites"});
    actions
        .button(kw! {rowAction:"favorite",icon:"bookmark",title:"Add favorite"})
        .dataController(kw! {func:"treeFavoriteToggle",favoriteKey:key});
    actions
        .button(kw! {icon:"info",title:"Inspect attributes"})
        .dataController(kw! {func:"treeInspect"});
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The payload that Python writes for `TreeStoreResolver()`, gramlot core `src/gramlot/tree_store.py`.
    const PYTHON_PAYLOAD: &str = r#"::RSLV:{"resolver_module":"gramlot.tree_store","resolver_class":"TreeStoreResolver","args":[],"kwargs":{"cache_time":-1,"read_only":null,"retry_policy":null,"as_bag":null}}"#;

    #[test]
    fn relation_actions_use_registered_icon_names() {
        let mut root = Vec::new();
        relation_tree(&mut root, "model", "invc.customer", "invoice-model-tree");
        let source = crate::recipe::source(root).unwrap();
        for (index, icon) in ["bookmark", "info"].iter().enumerate() {
            let path = format!("div_0.tree_0.rowActions.button_{index}");
            let button = source.get_node(&path).unwrap();
            assert_eq!(button.attrs["icon"], Value::from(*icon));
        }
    }

    #[test]
    fn a_branch_carries_the_python_payload() {
        let Value::Resolver(resolver) = branch() else {
            panic!("a resolver")
        };
        assert_eq!(resolver.to_wire_string().unwrap(), PYTHON_PAYLOAD);
    }
}
