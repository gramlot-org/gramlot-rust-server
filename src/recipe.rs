//! A Gramlot XML Recipe built in Rust: an element tree written with quick-xml.
//!
//! An `El` is one Source node: a tag, its attributes in order, an optional text value
//! and its children. `recipe` wraps the children of `main` in the `<gramlot>` root.
//! Attribute and text values are strings. Typed literals use the TYTX suffixes
//! (`int`, `boolean`); pointers such as `^.title` stay plain strings.
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;

pub struct El {
    tag: String,
    attrs: Vec<(String, String)>,
    text: Option<String>,
    children: Vec<El>,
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

/// A boolean literal with the TYTX `B` suffix.
pub fn boolean(value: bool) -> String {
    format!("{value}::B")
}

impl El {
    /// Add one attribute.
    pub fn a(mut self, name: &str, value: impl Into<String>) -> Self {
        self.attrs.push((name.to_owned(), value.into()));
        self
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
