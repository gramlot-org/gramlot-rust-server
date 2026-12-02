//! A Gramlot XML Recipe built in Rust: an element tree written with quick-xml.
//!
//! An `El` is one Source node: a tag, its attributes in order, an optional text value
//! and its children. `recipe` wraps the children of `main` in the `<gramlot>` root.
//! Attribute and text values are strings. Typed literals use the TYTX suffixes
//! (`int`, `boolean`); pointers such as `^.title` stay plain strings.
use genro_toolbox::Kwargs;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;

pub struct El {
    tag: String,
    attrs: Vec<(String, String)>,
    text: Option<String>,
    children: Vec<El>,
}

/// A parent for programmatic recipes. Each generated method appends one child.
///
/// ```
/// use gramlot_rust_server::{kw, recipe::{Pane, recipe}};
/// let mut page = Vec::new();
/// let mut form = page.formlet(kw! {});
/// form.textBoxArea(kw! { rows: 3, live: "^editing" });
/// assert_eq!(recipe(page), r#"<gramlot><main><formlet><textBoxArea rows="3::L" live="^editing"/></formlet></main></gramlot>"#);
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
    /// Update attributes on a previously declared Source node, including frame accessors.
    pub fn set_attrs(&mut self, attrs: Kwargs<AttrValue>) {
        let attributes = el("node").attrs(attrs).attrs;
        for (key, value) in attributes {
            self.0.attrs.retain(|(existing, _)| existing != &key);
            self.0.attrs.push((key, value));
        }
    }

    pub fn set_text(&mut self, value: impl AsRef<str>) {
        self.0.text = Some(text(value.as_ref()));
    }

    pub fn with_reference(self, reference: &SourceReference) -> Self {
        self.0.attrs.push(("__ref".into(), reference.0.clone()));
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

/// Recipe accessors for the shared frameGrid composition. The JS builder resolves
/// each accessor against the frame it creates when it reads the recipe.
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

/// A new element without attributes, text or children.
pub fn el(tag: &str) -> El {
    El {
        tag: tag.to_owned(),
        attrs: Vec::new(),
        text: None,
        children: Vec::new(),
    }
}

/// An integer literal with the TYTX `L` suffix.
pub fn int(value: i64) -> String {
    format!("{value}::L")
}

/// Preserve literal text that contains a TYTX suffix delimiter.
pub fn text(value: &str) -> String {
    crate::bag::wire_text(value)
}

/// A real literal with the TYTX R suffix.
pub fn real(value: f64) -> String {
    format!("{value}::R")
}

/// A boolean literal with the TYTX `B` suffix.
pub fn boolean(value: bool) -> String {
    format!("{value}::B")
}

/// Encode a JSON object or array as a typed XML Recipe attribute.
pub fn compound(value: serde_json::Value) -> String {
    assert!(
        value.is_object() || value.is_array(),
        "compound attributes require an object or array"
    );
    format!("{}::JS", crate::bag::wire_json(&value))
}

/// A native attribute encoded once for the XML Recipe writer.
pub struct AttrValue(String);

impl From<serde_json::Value> for AttrValue {
    fn from(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Array(_) | serde_json::Value::Object(_) => Self(compound(value)),
            serde_json::Value::Null => Self("::NN".into()),
            serde_json::Value::Bool(b) => Self::from(b),
            serde_json::Value::String(s) => Self::from(s),
            serde_json::Value::Number(n) if n.is_f64() => Self::from(n.as_f64().unwrap()),
            serde_json::Value::Number(n) => Self(format!("{n}::L")),
        }
    }
}

impl TryFrom<genro_bag::Bag> for AttrValue {
    type Error = String;
    fn try_from(value: genro_bag::Bag) -> Result<Self, Self::Error> {
        let encoded = crate::bag::DataValue::try_from(value)?.to_wire();
        Ok(Self(encoded.as_str().ok_or("Expected encoded Bag")?.to_owned()))
    }
}

impl From<crate::bag::Bag> for AttrValue {
    fn from(value: crate::bag::Bag) -> Self {
        Self(value.to_tytx())
    }
}

impl From<&str> for AttrValue {
    fn from(value: &str) -> Self {
        Self(text(value))
    }
}

impl From<String> for AttrValue {
    fn from(value: String) -> Self {
        Self(text(&value))
    }
}

impl From<i64> for AttrValue {
    fn from(value: i64) -> Self {
        Self(int(value))
    }
}

impl From<i32> for AttrValue {
    fn from(value: i32) -> Self {
        Self::from(i64::from(value))
    }
}

impl From<bool> for AttrValue {
    fn from(value: bool) -> Self {
        Self(boolean(value))
    }
}

impl From<f64> for AttrValue {
    fn from(value: f64) -> Self {
        Self(real(value))
    }
}

/// The identity shared by a Source node and the controllers that refer to it.
pub struct SourceReference(String);

impl SourceReference {
    pub fn new() -> Self {
        Self(crate::token::<16>())
    }
    pub fn node_attr(&self) -> AttrValue {
        AttrValue(self.node())
    }
    pub fn dom_attr(&self) -> AttrValue {
        AttrValue(self.dom())
    }
    pub fn node(&self) -> String {
        compound(serde_json::json!({"$gramlotRef": self.0, "kind": "node"}))
    }
    pub fn dom(&self) -> String {
        compound(serde_json::json!({"$gramlotRef": self.0, "kind": "dom"}))
    }
}

impl Default for SourceReference {
    fn default() -> Self {
        Self::new()
    }
}

impl El {
    pub fn reference(self, reference: &SourceReference) -> Self {
        self.a("__ref", &reference.0)
    }

    /// Add one attribute.
    pub fn a(mut self, name: &str, value: impl Into<String>) -> Self {
        self.attrs.push((name.to_owned(), value.into()));
        self
    }

    /// Append attributes in declaration order using the recipe's TYTX encoding.
    pub fn attrs(self, attrs: Kwargs<AttrValue>) -> Self {
        attrs
            .into_iter()
            .fold(self, |node, (name, value)| node.a(name, value.0))
    }

    /// Set the text value of the node.
    pub fn t(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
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

    /// In an anonymous host every declared Source authorization rule is closed.
    pub(crate) fn anonymous(mut self) -> Option<Self> {
        if self.attrs.iter().any(|(key, _)| key == "auth") {
            return None;
        }
        self.children = self
            .children
            .into_iter()
            .filter_map(El::anonymous)
            .collect();
        Some(self)
    }

    fn write(&self, writer: &mut Writer<Vec<u8>>) -> std::io::Result<()> {
        let mut start = BytesStart::new(self.tag.as_str());
        for (name, value) in &self.attrs {
            start.push_attribute((name.as_str(), value.as_str()));
        }
        if self.text.is_none() && self.children.is_empty() {
            return writer.write_event(Event::Empty(start));
        }
        writer.write_event(Event::Start(start))?;
        if let Some(text) = &self.text {
            writer.write_event(Event::Text(BytesText::new(text)))?;
        }
        for child in &self.children {
            child.write(writer)?;
        }
        writer.write_event(Event::End(BytesEnd::new(self.tag.as_str())))
    }
}

/// The XML Recipe string of a fragment: `<gramlot><main>` with the given children.
pub fn recipe(children: Vec<El>) -> String {
    let mut writer = Writer::new(Vec::new());
    el("gramlot")
        .c(el("main").cs(children))
        .write(&mut writer)
        .expect("writing to a Vec does not fail");
    String::from_utf8(writer.into_inner()).expect("the recipe is UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compound_preserves_literal_suffixes_inside_arrays() {
        let typed = compound(json!({"defaults": ["34::L", 34, null, true]}));
        assert_eq!(typed, r#"{"defaults":["34::L::T",34,null,true]}::JS"#);
    }

    #[test]
    fn builder_distinguishes_a_bag_from_text_containing_its_wire_representation() {
        let bag = crate::bag::Bag::default();
        let wire = bag.to_tytx();
        let attrs: Kwargs<AttrValue> = crate::kw! { data: bag, literal: wire.clone() };
        assert_eq!(attrs[0].1.0, wire);
        assert_eq!(attrs[1].1.0, text(&wire));
    }

    #[test]
    fn native_bag_attribute_round_trips_dates() {
        let mut bag=genro_bag::Bag::new();
        bag.set_item("date",genro_bag::Value::from(genro_bag::genro_tytx::Value::Date("2026-01-15".parse().unwrap()))).unwrap();
        let encoded=AttrValue::try_from(bag).unwrap();
        let decoded=crate::bag::read_bag(&encoded.0).unwrap();
        assert!(matches!(decoded.get_item_static("date"),Some(genro_bag::Value::Scalar(genro_bag::genro_tytx::Value::Date(_)))));
    }

    #[test]
    #[cfg(feature="tree")]
    fn updating_attributes_preserves_existing_node_children() {
        let mut page=Vec::new();
        let mut node=page.div(crate::kw!{id:"old",title:"Retained"});
        node.span(crate::kw!{}).set_text("Child");
        node.set_attrs(crate::kw!{id:"new",hidden:false});
        let xml=recipe(page);
        assert!(xml.contains("id=\"new\""));assert!(!xml.contains("old"));
        assert!(xml.contains("Retained"));assert!(xml.contains("Child"));
    }

    #[test]
    fn anonymous_source_excludes_a_protected_branch() {
        let root = el("div")
            .c(el("section").a("auth", "admin").c(el("p").t("private")))
            .c(el("p").a("hidden", boolean(true)).t("hidden"));
        let xml = recipe(vec![root.anonymous().unwrap()]);
        assert!(!xml.contains("private"));
        assert!(xml.contains("hidden"));
    }
}
