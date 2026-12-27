//! The authoring API of a Rust page: an element tree that `GramlotBuilder::main` builds into a Source.
//!
//! An `El` is one Source element call: a tag, its attributes in order, an optional value, the
//! attributes set after the call (`set_attrs`, references) and its children. A page returns the
//! elements of `main`; `GramlotBuilder::main` makes the same calls that a Python page makes on
//! `root`, in the same order. Attribute values are native values (`AttrValue`).
use genro_bag::genro_tytx::Value as TytxValue;
use genro_bag::{Attrs, Value};
use genro_toolbox::Kwargs;

use crate::source::{uuid4_hex, GramlotBuilder, SourceNode};

pub struct El {
    tag: String,
    attrs: Attrs,
    text: Option<Value>,
    /// The attributes set after the element call (Python `node.set_attr`).
    updates: Attrs,
    children: Vec<El>,
}

/// A parent for programmatic recipes. Each generated method appends one child.
///
/// ```
/// use gramlot_rust_server::{kw, recipe::{Pane, source}};
/// let mut page = Vec::new();
/// let mut form = page.formlet(kw! {});
/// form.textBoxArea(kw! { rows: 3, live: "^editing" });
/// let bag = source(page).unwrap();
/// let node = bag.get_node("formlet_0.textBoxArea_0").unwrap();
/// assert_eq!(node.node_tag.as_deref(), Some("textBoxArea"));
/// ```
///
/// ```compile_fail
/// use gramlot_rust_server::{kw, recipe::{El, Pane}};
/// let mut page: Vec<El> = Vec::new();
/// page.textBoxAreaa(kw! {});
/// ```
#[cfg(feature = "tree")]
#[allow(non_snake_case)]
pub trait Pane {
    #[doc(hidden)]
    fn append_element(&mut self, element: El) -> Child<'_>;
    gramlot_tree::pane_methods!();
}

/// A mutable handle to the child just inserted into its parent's recipe.
#[cfg(feature = "tree")]
pub struct Child<'a>(&'a mut El);

#[cfg(feature = "tree")]
impl Child<'_> {
    /// Update attributes on a previously declared Source node, including frame accessors
    /// (Python `node.set_attr`).
    pub fn set_attrs(&mut self, attrs: Kwargs<AttrValue>) {
        self.0.updates.extend(
            attrs
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.0)),
        );
    }

    pub fn set_text(&mut self, value: impl AsRef<str>) {
        self.0.text = Some(Value::from(value.as_ref()));
    }

    /// Python `GramlotBuilder.reference(node)`: the node carries the identity of `reference`.
    pub fn with_reference(self, reference: &SourceReference) -> Self {
        self.0
            .updates
            .insert("__ref".into(), Value::from(reference.0.as_str()));
        self
    }
}

#[cfg(feature = "tree")]
impl Pane for Vec<El> {
    fn append_element(&mut self, element: El) -> Child<'_> {
        self.push(element);
        Child(self.last_mut().unwrap())
    }
}

#[cfg(feature = "tree")]
impl Pane for Child<'_> {
    fn append_element(&mut self, element: El) -> Child<'_> {
        self.0.children.append_element(element)
    }
}

/// The record pane of a frameForm or linkedForm.
#[cfg(feature = "tree")]
pub struct FrameForm<'a>(Child<'a>);

#[cfg(feature = "tree")]
impl FrameForm<'_> {
    pub fn record(&mut self) -> Child<'_> {
        self.0.append_element(el("record"))
    }
}

/// The accessors of the frame that frameGrid composes (Python `frame.grid`, `frame.top`,
/// `frame.bottom`). `GramlotBuilder::main` resolves each accessor against the frame.
#[cfg(feature = "tree")]
pub struct FrameGrid<'a>(Child<'a>);

#[cfg(feature = "tree")]
impl FrameGrid<'_> {
    pub fn grid(&mut self) -> Child<'_> {
        self.0.append_element(el("grid"))
    }

    pub fn top(&mut self) -> Child<'_> {
        self.0.append_element(el("top"))
    }

    pub fn bottom(&mut self) -> Child<'_> {
        self.0.append_element(el("bottom"))
    }
}

/// A new element without attributes, value or children.
pub fn el(tag: &str) -> El {
    El {
        tag: tag.to_owned(),
        attrs: Attrs::new(),
        text: None,
        updates: Attrs::new(),
        children: Vec::new(),
    }
}

/// An integer attribute value.
pub fn int(value: i64) -> AttrValue {
    AttrValue::from(value)
}

/// A text attribute value.
pub fn text(value: &str) -> AttrValue {
    AttrValue::from(value)
}

/// A real attribute value.
pub fn real(value: f64) -> AttrValue {
    AttrValue::from(value)
}

/// A boolean attribute value.
pub fn boolean(value: bool) -> AttrValue {
    AttrValue::from(value)
}

/// A JSON object or array as an attribute value (Python a dict or a list).
pub fn compound(value: serde_json::Value) -> AttrValue {
    assert!(
        value.is_object() || value.is_array(),
        "compound attributes require an object or array"
    );
    AttrValue::from(value)
}

/// A native attribute value of a Source node.
pub struct AttrValue(Value);

impl AttrValue {
    pub fn into_value(self) -> Value {
        self.0
    }
}

// A Bag node already holds a native value. Encoding it as a JSON field
// here would turn dates, times and exact decimals into string literals.
impl From<Value> for AttrValue {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl From<serde_json::Value> for AttrValue {
    fn from(value: serde_json::Value) -> Self {
        Self(Value::from(value))
    }
}

impl TryFrom<genro_bag::Bag> for AttrValue {
    type Error = String;
    fn try_from(value: genro_bag::Bag) -> Result<Self, Self::Error> {
        Ok(Self(Value::Bag(value)))
    }
}

impl From<crate::bag::Bag> for AttrValue {
    fn from(value: crate::bag::Bag) -> Self {
        Self(Value::Bag(
            crate::bag::read_bag(&value.to_tytx()).expect("a Data Bag reads back"),
        ))
    }
}

impl From<&str> for AttrValue {
    fn from(value: &str) -> Self {
        Self(Value::from(value))
    }
}

impl From<String> for AttrValue {
    fn from(value: String) -> Self {
        Self(Value::from(value))
    }
}

impl From<i64> for AttrValue {
    fn from(value: i64) -> Self {
        Self(Value::from(value))
    }
}

impl From<i32> for AttrValue {
    fn from(value: i32) -> Self {
        Self::from(i64::from(value))
    }
}

impl From<bool> for AttrValue {
    fn from(value: bool) -> Self {
        Self(Value::from(value))
    }
}

impl From<f64> for AttrValue {
    fn from(value: f64) -> Self {
        Self(Value::Scalar(TytxValue::Float(value)))
    }
}

/// The identity shared by a Source node and the controllers that refer to it
/// (Python the `__ref` of `GramlotBuilder.reference`, `uuid4().hex`).
pub struct SourceReference(String);

impl SourceReference {
    pub fn new() -> Self {
        Self(uuid4_hex())
    }
    /// Python `GramlotBuilder.reference(node)`: `{"$gramlotRef": ref, "kind": "node"}`.
    /// A reference has only the kind `node`: the page gets the DOM element with
    /// `gramlot.dom.getDomNode(node)`.
    pub fn node_attr(&self) -> AttrValue {
        AttrValue::from(self.node())
    }
    pub fn node(&self) -> serde_json::Value {
        serde_json::json!({"$gramlotRef": self.0, "kind": "node"})
    }
}

impl Default for SourceReference {
    fn default() -> Self {
        Self::new()
    }
}

impl El {
    pub fn reference(mut self, reference: &SourceReference) -> Self {
        self.updates
            .insert("__ref".into(), Value::from(reference.0.as_str()));
        self
    }

    /// Add one attribute.
    pub fn a(mut self, name: &str, value: impl Into<AttrValue>) -> Self {
        self.attrs.insert(name.to_owned(), value.into().0);
        self
    }

    /// Append attributes in declaration order.
    pub fn attrs(self, attrs: Kwargs<AttrValue>) -> Self {
        attrs
            .into_iter()
            .fold(self, |node, (name, value)| node.a(name, value))
    }

    /// Set the value of the node.
    pub fn t(mut self, text: impl Into<String>) -> Self {
        self.text = Some(Value::from(text.into()));
        self
    }

    /// Append one child.
    pub fn c(mut self, child: El) -> Self {
        self.children.push(child);
        self
    }

    /// Append several children in order.
    pub fn cs(mut self, children: impl IntoIterator<Item = El>) -> Self {
        self.children.extend(children);
        self
    }
}

impl GramlotBuilder {
    /// Python `page.main(builder.root)`: a Python page calls the elements on `root`; a Rust page
    /// returns them as `El` trees, and this method makes the same calls in the same order.
    pub fn main(&mut self, children: Vec<El>) -> Result<(), String> {
        for child in children {
            self.build_element(None, child)?;
        }
        Ok(())
    }

    /// Make the element call of `element` on `parent`, then the calls of its children.
    /// Python has no such method: the calls are the code of the page.
    fn build_element(&mut self, parent: Option<&SourceNode>, element: El) -> Result<(), String> {
        let El {
            tag,
            attrs,
            text,
            updates,
            children,
        } = element;
        let node = match tag.as_str() {
            "fsStore" => self.fs_store(parent.ok_or("fsStore requires a grid")?, attrs)?,
            "formStore" => self.form_store(parent.ok_or("formStore requires a parent")?, attrs)?,
            "frameForm" | "linkedForm" => {
                let (frame, record) = if tag == "frameForm" {
                    self.frame_form(parent, attrs)?
                } else {
                    self.linked_form(parent.ok_or("linkedForm requires a grid")?, attrs)?
                };
                self.set_attr(&frame, updates);
                for accessor in children {
                    if accessor.tag != "record" {
                        return Err(format!("{tag} has no accessor '{}'", accessor.tag));
                    }
                    self.set_attr(&record, accessor.updates);
                    for child in accessor.children {
                        self.build_element(Some(&record), child)?;
                    }
                }
                return Ok(());
            }
            "frameGrid" => {
                let frame = self.frame_grid(parent, attrs)?;
                for accessor in children {
                    let El {
                        tag,
                        updates,
                        children,
                        ..
                    } = accessor;
                    let node = match tag.as_str() {
                        "grid" => self.frame_grid_node(&frame)?,
                        "top" | "bottom" => self.frame_region(&frame, &tag)?,
                        other => return Err(format!("frameGrid has no accessor '{other}'")),
                    };
                    self.set_attr(&node, updates);
                    for child in children {
                        self.build_element(Some(&node), child)?;
                    }
                }
                return Ok(());
            }
            "codeMirrorWithOptions" => self.code_mirror_with_options(parent, attrs)?,
            "htmlEditor" => self.html_editor(parent, attrs)?,
            "markdownEditor" => self.markdown_editor(parent, attrs)?,
            _ => self.call(parent, &tag, text.unwrap_or_default(), attrs)?,
        };
        self.set_attr(&node, updates);
        for child in children {
            self.build_element(Some(&node), child)?;
        }
        Ok(())
    }
}

/// The Source of `children` as the anonymous host sends it: `GramlotBuilder::main`, then
/// `wire_source` with an `auth` evaluator that refuses every rule (no user is authenticated).
pub fn source(children: Vec<El>) -> Result<genro_bag::Bag, String> {
    localized_source(children, None)
}

pub(crate) fn localized_source(
    children: Vec<El>,
    translations: Option<crate::source::Translations<'_>>,
) -> Result<genro_bag::Bag, String> {
    let mut builder = GramlotBuilder::new();
    builder.main(children)?;
    crate::source::copy_source(
        &builder.source,
        &|_rule: &str| Some("not_authenticated"),
        translations,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(feature = "tree")]
    #[test]
    fn canvas_svg_accepts_a_movable_svg_group() {
        use crate::kw;

        let mut page = Vec::new();
        let mut canvas = page.canvasSvg(kw! { height: "350px" });
        let mut svg = canvas.svg(kw! { movable: true, width: 600, height: 280 });
        svg.g(kw! { movable: true, moveId: "A" });
        let bag = source(page).unwrap();
        let group = bag.get_node("canvasSvg_0.svg_0.g_0").unwrap();
        assert_eq!(group.node_tag.as_deref(), Some("g"));
    }

    #[test]
    fn translation_only_changes_qualified_source_literals() {
        let translations = std::collections::HashMap::from([
            ("Search::[en]".into(), "Cerca".into()),
            ("^field::[en]".into(), "wrong".into()),
            ("Name::[en/customer]".into(), "Cliente".into()),
        ]);
        let children = vec![el("callbackSelect")
            .a("id", "Search")
            .a("placeholder", "Search")
            .a("lbl", "Name::[en/customer]")
            .a("value", "^field")];
        let source = localized_source(children, Some(("en", &translations))).unwrap();
        let attrs = &source.get_node("callbackSelect_0").unwrap().attrs;
        assert_eq!(attrs.get("id"), Some(&Value::from("Search")));
        assert_eq!(attrs.get("placeholder"), Some(&Value::from("Cerca")));
        assert_eq!(attrs.get("lbl"), Some(&Value::from("Cliente")));
        assert_eq!(attrs.get("value"), Some(&Value::from("^field")));
    }

    #[test]
    fn source_language_context_empty_binding_and_auth() {
        let translations = std::collections::HashMap::from([
            ("Apri::[it]".into(), "Open".into()),
            ("Apri::[en]".into(), "wrong source".into()),
            ("Apri::[it/menu]".into(), "Open menu".into()),
            ("Vuoto::[it]".into(), String::new()),
        ]);
        let children = vec![
            el("button").t("Apri").a("aria_label", "Apri::[it/menu]"),
            el("button").t("Vuoto::[it]"),
            el("button").t("Manca::[it]"),
            el("button").t("^.label"),
            el("section").a("auth", "admin").c(el("button").t("Apri")),
        ];
        let result = localized_source(children, Some(("it", &translations))).unwrap();
        let first = result.get_node("button_0").unwrap();
        assert_eq!(first.value, Value::from("Open"));
        assert_eq!(first.attrs["aria_label"], Value::from("Open menu"));
        for (path, expected) in [
            ("button_1", "Vuoto"),
            ("button_2", "Manca"),
            ("button_3", "^.label"),
        ] {
            assert_eq!(result.get_node(path).unwrap().value, Value::from(expected));
        }
        assert!(result.get_node("section_0").is_none());
    }

    #[test]
    fn source_without_a_service_removes_only_literal_markers() {
        let children = vec![el("button")
            .t("Apri::[it]")
            .a("aria_label", "^.label::[it]")];
        let result = localized_source(children, None).unwrap();
        let button = result.get_node("button_0").unwrap();
        assert_eq!(button.value, Value::from("Apri"));
        assert_eq!(button.attrs["aria_label"], Value::from("^.label::[it]"));
    }

    #[test]
    fn editor_options_are_scoped_and_composed_before_projection() {
        let instances = [".left", ".right"].map(|path| {
            el("codeMirrorWithOptions")
                .a("datapath", path)
                .a("value", "^.source")
                .a("language", "python")
                .a("theme", "^.theme")
        });
        let result = source(Vec::from(instances)).unwrap();
        assert_eq!(result.nodes().len(), 2);
        for (index, path) in [".left", ".right"].iter().enumerate() {
            let node = &result.nodes()[index];
            assert_eq!(node.node_tag.as_deref(), Some("borderContainer"));
            assert_eq!(node.attrs["datapath"], Value::from(*path));
            let Value::Bag(children) = &node.value else {
                panic!()
            };
            let center = children
                .nodes()
                .iter()
                .find(|n| n.attrs.get("region") == Some(&Value::from("center")))
                .unwrap();
            let Value::Bag(content) = &center.value else {
                panic!()
            };
            let editor = content
                .nodes()
                .iter()
                .find(|n| n.node_tag.as_deref() == Some("codeMirror"))
                .unwrap();
            assert_eq!(editor.attrs["theme"], Value::from("^.theme"));
            assert_eq!(editor.attrs["language"], Value::from("^.settings.language"));
            assert_eq!(editor.attrs["value"], Value::from("^.source"));
            assert!(content
                .nodes()
                .iter()
                .any(|n| n.node_tag.as_deref() == Some("dialog")));
        }
        assert!(source(vec![el("codeMirrorWithOptions").a("value", "^.source")]).is_err());
    }

    #[test]
    fn typed_data_setters_keep_native_values_through_localization() {
        let data = crate::bag::read_bag(
            r#"{"rows":[[[],"date",null,"2026-10-16::D",{}],[[],"time",null,"09:30:00.000::H",{}],[[],"exact",null,"9007199254740993.25::N",{}]]}::JS::X"#,
        )
        .unwrap();
        let translations = std::collections::HashMap::new();
        let setters = data
            .nodes()
            .iter()
            .map(|node| {
                el("dataSetter")
                    .a("destination_path", node.label.as_str())
                    .a("value", node.value.clone())
            })
            .collect();
        let result = localized_source(setters, Some(("en", &translations))).unwrap();
        assert_eq!(result.nodes().len(), 3);
        for (input, output) in data.nodes().iter().zip(result.nodes().iter()) {
            assert!(!matches!(&input.value, Value::Scalar(TytxValue::Str(_))));
            assert_eq!(output.attrs["value"], input.value);
        }
    }

    #[test]
    fn marked_data_preserves_keys_and_plain_values() {
        let translations = std::collections::HashMap::from([
            ("Overview::[en]".into(), "概览".into()),
            ("Save::[en/menu]".into(), "保存".into()),
        ]);
        let data = crate::bag::Bag::from([crate::bag::BagNode::new(
            "e01",
            serde_json::json!("Overview::[en]"),
        )
        .attr("key", "frame_0|/page")
        .attr("trail", serde_json::json!(["Save::[en/menu]", "Overview"]))]);
        let result = localized_source(
            vec![el("dataSetter")
                .a("destination_path", ".searchIndex")
                .a("value", data)],
            Some(("en", &translations)),
        )
        .unwrap();
        let Value::Bag(index) = &result.nodes()[0].attrs["value"] else {
            panic!()
        };
        let row = index.get_node("e01").unwrap();
        assert_eq!(row.value, Value::from("概览"));
        assert_eq!(row.attrs["key"], Value::from("frame_0|/page"));
        assert_eq!(
            row.attrs["trail"],
            Value::from(serde_json::json!(["保存", "Overview"]))
        );
        let mut rpc =
            Value::from(serde_json::json!({"e01":["Overview::[en]","Overview","^.id","X::[en]"]}));
        crate::source::localize_data(&mut rpc, Some(("en", &translations)));
        assert_eq!(
            rpc,
            Value::from(serde_json::json!({"e01":["概览","Overview","^.id","X"]}))
        );
    }

    #[test]
    fn qualified_grid_parameters_keep_technical_keys() {
        let translations = std::collections::HashMap::from([
            ("Prezzo::[it]".into(), "Price".into()),
            ("Unità::[it]".into(), "Unit".into()),
        ]);
        let children = vec![el("column")
            .a("field", "Prezzo")
            .a("name", "Prezzo")
            .a("title", "Unità")];
        let result = localized_source(children, Some(("it", &translations))).unwrap();
        let column = &result.get_node("column_0").unwrap().attrs;
        assert_eq!(column["field"], Value::from("Prezzo"));
        assert_eq!(column["name"], Value::from("Price"));
        assert_eq!(column["title"], Value::from("Unit"));
    }

    #[test]
    fn compound_keeps_native_values() {
        let value = compound(json!({"defaults": ["34::L", 34, null, true]})).into_value();
        let Value::Object(map) = value else {
            panic!("an object")
        };
        assert_eq!(
            map["defaults"],
            Value::List(vec![
                Value::from("34::L"),
                Value::from(34_i64),
                Value::default(),
                Value::from(true)
            ])
        );
    }

    #[test]
    #[cfg(feature = "tree")]
    fn updating_attributes_preserves_existing_node_children() {
        let mut page = Vec::new();
        let mut node = page.div(crate::kw! {id:"old",title:"Retained"});
        node.span(crate::kw! {}).set_text("Child");
        node.set_attrs(crate::kw! {id:"new",hidden:false});
        let bag = source(page).unwrap();
        let div = bag.get_node("div_0").unwrap();
        assert_eq!(div.attrs["id"], Value::from("new"));
        assert_eq!(div.attrs["title"], Value::from("Retained"));
        assert_eq!(
            bag.get_node("div_0.span_0").unwrap().value,
            Value::from("Child")
        );
    }

    #[test]
    fn anonymous_source_excludes_a_protected_branch() {
        let root = el("div")
            .c(el("section").a("auth", "admin").c(el("p").t("private")))
            .c(el("p").a("hidden", boolean(true)).t("hidden"));
        let bag = source(vec![root]).unwrap();
        assert!(bag.get_node("div_0.section_0").is_none());
        assert_eq!(
            bag.get_node("div_0.p_0").unwrap().value,
            Value::from("hidden")
        );
    }
}
