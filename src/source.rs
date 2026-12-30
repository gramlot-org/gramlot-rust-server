//! The Source of a Rust page, built as the Python GramlotBuilder builds it.
//!
//! Translation of the Gramlot core, commit d6926de2 (`feat/290-tytxl`):
//! - `src/gramlot/page/builder.py`: GramlotBuilder, the frame composites, the editor toolbars
//!   and the menu slots;
//! - `src/gramlot/page/source.py`: the frame accessors and `authorized_copy`;
//! - the element path of genro-builders 0.31.0, `builder/_grammar.py`: the element wrapper of
//!   `__getattr__`, `set_child` and `_command_on_node`.
//!
//! The schema data comes from the Python builder: `tree/source_grammar.py` writes
//! `src/source_grammar.json`.
//!
//! Not translated: the validation of genro-builders and of GramlotBuilder
//! (`_validate_call_args`, `_validate_parent_tags`, `_validate_sub_tags`, the `node_id`
//! check). This builder accepts a Source that Python refuses.
//!
//! A Python Source node is an object. Rust gives the path of the node from the Source root,
//! its tag and the dialect of its children (`SourceNode`).
use std::{collections::HashMap, sync::LazyLock};

use genro_bag::genro_tytx::Value as TytxValue;
use genro_bag::{Attrs, Bag, BagClass, BagNode, Value, WriteOptions};
use regex::Regex;
use serde::Deserialize;

mod editor_options;
mod forms;

type Result<T> = std::result::Result<T, String>;

// Builder's framework call keywords, accepted by every element.
const FRAMEWORK_ATTRIBUTES: &[&str] = &[
    "node_label",
    "node_position",
    "nodeId",
    "target_id",
    "datapath",
    "iterate",
    "store",
    "_tag",
    "_meta",
    "ns",
];
// Source meta attributes of every node (Builder JS META_ATTRS).
const META_ATTRIBUTES: &[&str] = &[
    "_meta",
    "datapath",
    "nodeId",
    "ns",
    "form",
    "formId",
    "_anchor",
    "updateOn",
    "_workspace",
    "_workspace_path",
    "childname",
];
// Export formats of the grid:export command, in dialog order.
const EXPORT_FORMATS: &[&str] = &["csv", "json", "tytx", "xml", "xlsx"];
// frameGrid composes these grid attributes itself; its own parameters reach the grid too.
const FRAME_GRID_COMPOSED: &[&str] = &["node_label", "frameTarget", "nodeId"];
const FRAME_GRID_PARAMETERS: &[&str] = &["storepath", "rowMode", "structpath"];
// An editor frame composes these canvas attributes itself.
const EDITOR_FRAME_COMPOSED: &[&str] = &["node_label", "frameTarget"];

/// One command of an editor namespace (Python: the dict of a command).
pub struct EditorCommand {
    pub label: &'static str,
    pub publish: &'static str,
    pub icon: &'static str,
    pub tooltip: Option<&'static str>,
}

const fn command(label: &'static str, publish: &'static str, icon: &'static str) -> EditorCommand {
    EditorCommand {
        label,
        publish,
        icon,
        tooltip: None,
    }
}

const fn command_tip(
    label: &'static str,
    publish: &'static str,
    icon: &'static str,
    tooltip: &'static str,
) -> EditorCommand {
    EditorCommand {
        label,
        publish,
        icon,
        tooltip: Some(tooltip),
    }
}

// Translation of js/src/components/html-editor-commands.js (the reference): same constants, same names.
// Commands of the htmlEditor namespace, delivered by publication to the frame's htmlEditorCanvas.
pub const HTML_EDITOR_COMMANDS: &[(&str, EditorCommand)] = &[
    ("undo", command("Undo", "undo", "undo")),
    ("redo", command("Redo", "redo", "redo")),
    (
        "paragraph",
        command_tip("Paragraph", "paragraph", "paragraph", "Block format"),
    ),
    ("bold", command("Bold", "bold", "bold")),
    ("italic", command("Italic", "italic", "italic")),
    ("underline", command("Underline", "underline", "underline")),
    (
        "strikethrough",
        command("Strikethrough", "strikethrough", "strikethrough"),
    ),
    (
        "color",
        command_tip("Color", "color", "palette", "Text and background color"),
    ),
    ("eraser", command("Clear formatting", "eraser", "eraser")),
    ("ul", command("Bulleted list", "ul", "list-bulleted")),
    ("ol", command("Numbered list", "ol", "list-numbered")),
    ("outdent", command("Decrease indent", "outdent", "outdent")),
    ("indent", command("Increase indent", "indent", "indent")),
    ("align", command("Align", "align", "align-left")),
    (
        "link",
        command_tip("Link", "link", "link", "Insert or edit a link"),
    ),
    (
        "image",
        command_tip("Image", "image", "image", "Insert an image"),
    ),
    (
        "table",
        command_tip("Table", "table", "table", "Insert a table"),
    ),
    ("hr", command("Horizontal line", "hr", "horizontal-rule")),
    (
        "find",
        command_tip("Find", "find", "search", "Find and replace"),
    ),
    (
        "selectall",
        command("Select all", "selectall", "select-all"),
    ),
];
// Block formats of htmlEditor:paragraph, by tag parameter, in menu order.
pub const HTML_EDITOR_BLOCKS: &[(&str, &str)] = &[
    ("p", "Paragraph"),
    ("h1", "Heading 1"),
    ("h2", "Heading 2"),
    ("h3", "Heading 3"),
    ("h4", "Heading 4"),
    ("blockquote", "Quote"),
    ("pre", "Code"),
];
// Alignments of htmlEditor:align, by value parameter, with their captions and icons.
pub const HTML_EDITOR_ALIGNMENTS: &[(&str, (&str, Option<&str>))] = &[
    ("left", ("Left", Some("align-left"))),
    ("center", ("Center", Some("align-center"))),
    ("right", ("Right", Some("align-right"))),
    ("justify", ("Justify", Some("align-justify"))),
];
// Toolbar groups of htmlEditor, by name, with their commands in order.
pub const HTML_EDITOR_GROUPS: &[(&str, &[&str])] = &[
    ("history", &["undo", "redo"]),
    (
        "format",
        &[
            "paragraph",
            "bold",
            "italic",
            "underline",
            "strikethrough",
            "color",
            "eraser",
        ],
    ),
    ("lists", &["ul", "ol", "outdent", "indent", "align"]),
    ("insert", &["link", "image", "table", "hr"]),
    ("tools", &["find", "selectall"]),
];
// The standard toolbar: all the groups, in order.
pub const HTML_EDITOR_TOOLBAR: &[&str] = &["history", "format", "lists", "insert", "tools"];

// Translation of js/src/components/markdown-editor-commands.js (the reference): same constants, same names.
// Commands of the markdownEditor namespace, delivered by publication to the frame's markdownEditorCanvas.
pub const MARKDOWN_EDITOR_COMMANDS: &[(&str, EditorCommand)] = &[
    ("undo", command("Undo", "undo", "undo")),
    ("redo", command("Redo", "redo", "redo")),
    (
        "paragraph",
        command_tip("Paragraph", "paragraph", "paragraph", "Block format"),
    ),
    ("bold", command("Bold", "bold", "bold")),
    ("italic", command("Italic", "italic", "italic")),
    ("code", command_tip("Code", "code", "code", "Inline code")),
    ("ul", command("Bulleted list", "ul", "list-bulleted")),
    ("ol", command("Numbered list", "ol", "list-numbered")),
    ("outdent", command("Decrease indent", "outdent", "outdent")),
    ("indent", command("Increase indent", "indent", "indent")),
    (
        "link",
        command_tip("Link", "link", "link", "Insert or edit a link"),
    ),
    (
        "image",
        command_tip("Image", "image", "image", "Insert an image"),
    ),
    ("hr", command("Horizontal line", "hr", "horizontal-rule")),
];
// Block formats of markdownEditor:paragraph, by tag parameter, in menu order.
pub const MARKDOWN_EDITOR_BLOCKS: &[(&str, &str)] = &[
    ("p", "Paragraph"),
    ("h1", "Heading 1"),
    ("h2", "Heading 2"),
    ("h3", "Heading 3"),
    ("h4", "Heading 4"),
    ("h5", "Heading 5"),
    ("h6", "Heading 6"),
    ("blockquote", "Quote"),
    ("pre", "Code"),
];
// Toolbar groups of markdownEditor, by name, with their commands in order.
pub const MARKDOWN_EDITOR_GROUPS: &[(&str, &[&str])] = &[
    ("history", &["undo", "redo"]),
    ("block", &["paragraph"]),
    ("marks", &["bold", "italic", "code"]),
    ("lists", &["ul", "ol", "outdent", "indent"]),
    ("insert", &["link", "image", "hr"]),
];
// The standard toolbar: all the groups, in order.
pub const MARKDOWN_EDITOR_TOOLBAR: &[&str] = &["history", "block", "marks", "lists", "insert"];

/// A list of choices: each key with its (caption, icon).
pub type Choices = &'static [(&'static str, (&'static str, Option<&'static str>))];

/// The evaluator of an `auth` rule: `None` accepts the rule, `Some(reason)` refuses it.
pub type Auth<'a> = &'a dyn Fn(&str) -> Option<&'static str>;

/// The description of an editor namespace for `editor_toolbar` (Python: the dict HTML_EDITOR).
/// `submenus` gives, by command name, (parameter, choices); `choices` gives each list of choices
/// as (key, (caption, icon)).
pub struct Editor {
    pub namespace: &'static str,
    pub commands: &'static [(&'static str, EditorCommand)],
    pub groups: &'static [(&'static str, &'static [&'static str])],
    pub submenus: &'static [(&'static str, (&'static str, &'static str))],
    pub choices: &'static [(&'static str, Choices)],
}

const fn blocks<const N: usize>(
    items: [(&'static str, &'static str); N],
) -> [(&'static str, (&'static str, Option<&'static str>)); N] {
    let mut result = [("", ("", None)); N];
    let mut index = 0;
    while index < N {
        result[index] = (items[index].0, (items[index].1, None));
        index += 1;
    }
    result
}

const HTML_EDITOR_BLOCK_CHOICES: [(&str, (&str, Option<&str>)); 7] = blocks([
    ("p", "Paragraph"),
    ("h1", "Heading 1"),
    ("h2", "Heading 2"),
    ("h3", "Heading 3"),
    ("h4", "Heading 4"),
    ("blockquote", "Quote"),
    ("pre", "Code"),
]);
const MARKDOWN_EDITOR_BLOCK_CHOICES: [(&str, (&str, Option<&str>)); 9] = blocks([
    ("p", "Paragraph"),
    ("h1", "Heading 1"),
    ("h2", "Heading 2"),
    ("h3", "Heading 3"),
    ("h4", "Heading 4"),
    ("h5", "Heading 5"),
    ("h6", "Heading 6"),
    ("blockquote", "Quote"),
    ("pre", "Code"),
]);

// The htmlEditor description for editor_toolbar: submenus by command name, as (parameter, choices).
pub const HTML_EDITOR: Editor = Editor {
    namespace: "htmlEditor",
    commands: HTML_EDITOR_COMMANDS,
    groups: HTML_EDITOR_GROUPS,
    submenus: &[
        ("paragraph", ("tag", "blocks")),
        ("align", ("value", "alignments")),
    ],
    choices: &[
        ("blocks", &HTML_EDITOR_BLOCK_CHOICES),
        ("alignments", HTML_EDITOR_ALIGNMENTS),
    ],
};
// The markdownEditor description for editor_toolbar: submenus by command name, as (parameter, choices).
pub const MARKDOWN_EDITOR: Editor = Editor {
    namespace: "markdownEditor",
    commands: MARKDOWN_EDITOR_COMMANDS,
    groups: MARKDOWN_EDITOR_GROUPS,
    submenus: &[("paragraph", ("tag", "blocks"))],
    choices: &[("blocks", &MARKDOWN_EDITOR_BLOCK_CHOICES)],
};

fn lookup<'a, T>(items: &'a [(&str, T)], key: &str) -> Option<&'a T> {
    items
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value)
}

/// The schema data of one element, as `tree/source_grammar.py` writes it
/// (Python: the dict of `BuilderBase._get_schema_info`).
#[derive(Deserialize)]
struct ElementInfo {
    #[serde(rename = "_meta")]
    meta: Option<serde_json::Value>,
    ns: Option<String>,
    node_label: Option<String>,
    collection_key: Option<String>,
    /// The child tags that this element declares at most once (Python `_is_singleton`).
    singletons: Vec<String>,
    declared_names: Vec<String>,
    intl_parameters: Option<Vec<String>>,
    /// The fields of a data element, in order (Python the keys of `call_args_validations`).
    fields: Option<Vec<String>>,
}

impl ElementInfo {
    fn meta_value(&self, key: &str) -> Option<&serde_json::Value> {
        self.meta.as_ref().and_then(|meta| meta.get(key))
    }
}

#[derive(Deserialize)]
struct Grammar {
    /// The schema tag of each Rust method name that is not the name itself (Python `schema_tag`
    /// and `_authored_tag`).
    tags: HashMap<String, String>,
    /// The names that `_authored_tag` refuses, with the error message.
    forbidden: HashMap<String, String>,
    /// The schema of each builder by dialect name: "gramlot" and each subbuilder.
    dialects: HashMap<String, HashMap<String, ElementInfo>>,
}

static GRAMMAR: LazyLock<Grammar> = LazyLock::new(|| {
    serde_json::from_str(include_str!("source_grammar.json"))
        .expect("src/source_grammar.json is the grammar export")
});

/// The dialect of the Gramlot builder.
const GRAMLOT: &str = "gramlot";

/// Python `GramlotBuilderBag`: a Bag of TYTX suffix "X" named "GramlotBuilderBag".
pub fn source_class() -> BagClass {
    BagClass::subclass("GramlotBuilderBag", "X")
}

/// Python `_get_schema_info`: the schema data of `tag` in the builder of `dialect`.
fn get_schema_info(dialect: &str, tag: &str) -> Option<&'static ElementInfo> {
    GRAMMAR
        .dialects
        .get(dialect)
        .and_then(|schema| schema.get(tag))
}

fn has_no_element(dialect: &str, tag: &str) -> String {
    let builder = if dialect == GRAMLOT {
        "GramlotBuilder".to_owned()
    } else {
        format!("{dialect} builder")
    };
    format!("'{builder}' has no element '{tag}'")
}

/// Python `uuid4().hex`.
pub fn uuid4_hex() -> String {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).expect("OS randomness");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::Scalar(TytxValue::Str(text)) => Some(text),
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Scalar(TytxValue::Bool(flag)) => Some(*flag),
        _ => None,
    }
}

/// Python truth value of an attribute value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Scalar(scalar)) => match scalar {
            TytxValue::Null => false,
            TytxValue::Bool(flag) => *flag,
            TytxValue::Int(number) => *number != 0,
            TytxValue::Float(number) => *number != 0.0,
            TytxValue::Str(text) => !text.is_empty(),
            _ => true,
        },
        Some(Value::List(items)) => !items.is_empty(),
        Some(Value::Object(items)) => !items.is_empty(),
        Some(Value::Bag(bag)) => !bag.nodes().is_empty(),
        Some(Value::Resolver(_)) => true,
    }
}

fn attrs<const N: usize>(items: [(&str, Value); N]) -> Attrs {
    items
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Python `object_extract(obj, "<prefix>*")` (`gramlot/object_extract.py`): the entries whose name
/// starts with the prefix, named without it, removed from `obj`.
fn object_extract(obj: &mut Attrs, keys: &str) -> Attrs {
    let prefix = keys.strip_suffix('*').expect("a prefix followed by *");
    let names: Vec<String> = obj
        .keys()
        .filter(|name| name.starts_with(prefix))
        .cloned()
        .collect();
    names
        .into_iter()
        .map(|name| {
            let value = obj.shift_remove(&name).expect("a listed name");
            (name[prefix.len()..].to_owned(), value)
        })
        .collect()
}

fn is_slot_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// Python `_menu_slot_parameters`: remove the `<slot>_<parameter>` attributes of each named slot;
/// return them by slot name.
fn menu_slot_parameters(slots: &Value, attributes: &mut Attrs) -> Result<HashMap<String, Attrs>> {
    let slots = text(slots).ok_or("menu slots must be a string")?;
    let mut parameters = HashMap::new();
    for entry in slots.split(',') {
        let name = entry.trim();
        if parameters.contains_key(name) || !is_slot_name(name) {
            continue;
        }
        let prefix = format!("{name}_");
        let mut found = Attrs::new();
        let keys: Vec<String> = attributes
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        for key in keys {
            let value = attributes.shift_remove(&key).expect("a listed key");
            found.insert(key[prefix.len()..].to_owned(), value);
        }
        parameters.insert(name.to_owned(), found);
    }
    Ok(parameters)
}

/// A Source node: the labels of its path from the Source root, its tag and the dialect of
/// its children (Python the node, its `node_tag` and its `_builder`).
#[derive(Clone, Debug)]
pub struct SourceNode {
    pub path: Vec<String>,
    pub tag: String,
    pub dialect: String,
}

fn bag_at<'a>(root: &'a mut Bag, path: &[String]) -> &'a mut Bag {
    path.iter().fold(root, |bag, label| {
        match &mut bag
            .get_node_mut(label)
            .expect("an existing Source node")
            .value
        {
            Value::Bag(children) => children,
            _ => panic!("a Source branch"),
        }
    })
}

fn node_at<'a>(root: &'a mut Bag, path: &[String]) -> &'a mut BagNode {
    let (label, parents) = path.split_last().expect("a node path");
    bag_at(root, parents)
        .get_node_mut(label)
        .expect("an existing Source node")
}

/// The dialect of the children of a node: its `_meta.subbuilder`, else the dialect of its parent.
fn node_dialect(node: &BagNode, parent_dialect: &str) -> String {
    match node.attrs.get("_meta") {
        Some(Value::Object(meta)) => meta
            .get("subbuilder")
            .and_then(text)
            .unwrap_or(parent_dialect)
            .to_owned(),
        _ => parent_dialect.to_owned(),
    }
}

/// Python `GramlotBuilder` with its Source root (`builder.source`).
pub struct GramlotBuilder {
    pub source: Bag,
}

impl Default for GramlotBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl GramlotBuilder {
    pub fn new() -> Self {
        Self {
            source: Bag::with_class(source_class()),
        }
    }

    /// Python `schema_tag` of the Gramlot dialect for a name of the Rust vocabulary.
    fn schema_tag(&self, name: &str) -> Option<String> {
        if let Some(tag) = GRAMMAR.tags.get(name) {
            return Some(tag.clone());
        }
        get_schema_info(GRAMLOT, name).map(|_| name.to_owned())
    }

    /// Python `_authored_tag`: the schema tag of an authored name; `data` is forbidden (P19).
    fn authored_tag(&self, name: &str) -> Result<String> {
        if let Some(message) = GRAMMAR.forbidden.get(name) {
            return Err(message.clone());
        }
        self.schema_tag(name)
            .ok_or_else(|| has_no_element(GRAMLOT, name))
    }

    /// Python `parent.<name>(value, **attrs)`: `element_call` on the root (`parent` None) or on a node.
    pub fn call(
        &mut self,
        parent: Option<&SourceNode>,
        name: &str,
        node_value: Value,
        attrs: Attrs,
    ) -> Result<SourceNode> {
        let dialect = parent
            .map_or(GRAMLOT, |node| node.dialect.as_str())
            .to_owned();
        // A subbuilder resolves the name in its own schema, without the Gramlot names.
        let tag = if dialect == GRAMLOT {
            self.authored_tag(name)?
        } else {
            name.to_owned()
        };
        match parent {
            None => self.wrapper(None, GRAMLOT, &tag, node_value, attrs),
            Some(node) => self.command_on_node(node, &tag, node_value, attrs),
        }
    }

    /// The element wrapper of genro-builders `BuilderBase.__getattr__`.
    fn wrapper(
        &mut self,
        parent: Option<&SourceNode>,
        dialect: &str,
        tag: &str,
        node_value: Value,
        mut kwargs: Attrs,
    ) -> Result<SourceNode> {
        let info = get_schema_info(dialect, tag).ok_or_else(|| has_no_element(dialect, tag))?;
        let node_value = if info.meta_value("data_element").is_some() {
            // Map the data-element positional field onto its schema field name.
            let fields = info.fields.as_deref().unwrap_or_default();
            if let (false, Some(field)) = (node_value.is_null(), fields.first()) {
                kwargs.insert(field.clone(), node_value);
            }
            Value::default()
        } else if node_value.is_null() {
            kwargs.get("node_value").cloned().unwrap_or_default()
        } else {
            node_value
        };
        // Python validates the call here (`_validate_call_args`): not translated.
        kwargs.shift_remove("node_value");
        kwargs.shift_remove("_tag");
        let node_label = match kwargs.shift_remove("node_label") {
            None => None,
            Some(label) if label.is_null() => None,
            Some(label) => Some(
                text(&label)
                    .ok_or("node_label must be a string")?
                    .to_owned(),
            ),
        };
        let node_position = kwargs.shift_remove("node_position");
        let mut child = self.add_element(
            parent,
            dialect,
            tag,
            node_value,
            node_label,
            node_position,
            kwargs,
        )?;
        // Sub-builder element: `_meta['subbuilder']` names the dialect active from this node down.
        if let Some(sub_name) = info.meta_value("subbuilder").and_then(|name| name.as_str()) {
            if sub_name.contains(':') {
                return Err(format!(
                    "'{tag}': subbuilder reference {sub_name:?} is not available in Rust"
                ));
            }
            child.dialect = sub_name.to_owned();
        }
        Ok(child)
    }

    /// GramlotBuilder `_add_element`: Builder's element insertion; a dict `value` of `dataSetter`
    /// becomes `Bag(value)` (P25).
    #[allow(clippy::too_many_arguments)]
    fn add_element(
        &mut self,
        build_where: Option<&SourceNode>,
        dialect: &str,
        node_tag: &str,
        mut node_value: Value,
        node_label: Option<String>,
        node_position: Option<Value>,
        mut attr: Attrs,
    ) -> Result<SourceNode> {
        let mut slots = None;
        let mut slot_parameters = None;
        if node_tag == "menu" {
            slots = attr.shift_remove("slots");
            if let Some(value) = &slots {
                slot_parameters = Some(menu_slot_parameters(value, &mut attr)?);
            }
        }
        if node_tag == "menu" && node_value.is_null() {
            node_value = Value::Bag(Bag::with_class(source_class()));
        }
        if node_tag == "menuline" && !node_value.is_null() && node_value != Value::from("-") {
            if attr.contains_key("command") {
                return Err("menuline command must be declared once".into());
            }
            attr.insert("command".into(), node_value);
            node_value = Value::default();
        }
        if node_tag == "dataSetter" {
            if let Some(value) = attr.get_mut("value") {
                if matches!(value, Value::Object(_)) {
                    let data = std::mem::take(value);
                    *value = Value::Bag(Bag::from_value(data, true).map_err(|e| format!("{e:?}"))?);
                }
            }
        }
        let child = self.set_child(
            build_where,
            dialect,
            node_tag,
            node_value,
            node_label,
            node_position,
            attr,
        )?;
        if let (Some(slots), Some(parameters)) = (slots, slot_parameters) {
            self.menu_slots(
                &child,
                text(&slots).expect("checked by menu_slot_parameters"),
                parameters,
            )?;
        }
        Ok(child)
    }

    /// Python `_menu_slots`: expand the menu declaration into ordinary Source children in author order.
    fn menu_slots(
        &mut self,
        bar: &SourceNode,
        slots: &str,
        _parameters: HashMap<String, Attrs>,
    ) -> Result<()> {
        for entry in slots.split(',') {
            let token = entry.trim();
            if token == "*" {
                self.call(
                    Some(bar),
                    "spacer",
                    Value::default(),
                    attrs([("flex", 1.into())]),
                )?;
            } else if token == "|" {
                self.call(Some(bar), "menuline", "-".into(), Attrs::new())?;
            } else if !token.is_empty() && token.chars().all(|c| c.is_ascii_digit()) {
                let size: i64 = token
                    .parse()
                    .map_err(|_| format!("Invalid menu slot: '{token}'"))?;
                self.call(
                    Some(bar),
                    "spacer",
                    Value::default(),
                    attrs([("size", size.into())]),
                )?;
            } else {
                if !is_slot_name(token) {
                    return Err(format!("Invalid menu slot: '{token}'"));
                }
                // A Rust page has no `slot_<name>` methods: Python without a Page.
                return Err(format!("Menu slot '{token}' requires a Page"));
            }
        }
        Ok(())
    }

    /// genro-builders `set_child`: create a child node in the target Bag.
    ///
    /// The label comes from what the parent declares about this tag: a collection
    /// (`collection_key`) gives the natural key; a tag declared at most once gives the tag;
    /// anything else gives the explicit `node_label`, the schema `node_label` or `_auto_label`.
    #[allow(clippy::too_many_arguments)]
    fn set_child(
        &mut self,
        build_where: Option<&SourceNode>,
        dialect: &str,
        node_tag: &str,
        node_value: Value,
        mut node_label: Option<String>,
        node_position: Option<Value>,
        mut attr: Attrs,
    ) -> Result<SourceNode> {
        let parent_check = match build_where {
            None => None,
            Some(parent) => match get_schema_info(dialect, &parent.tag) {
                Some(info) => Some((parent, info)),
                None => {
                    // A subbuilder envelope belongs to the host grammar: it imposes nothing here.
                    let envelope = node_at(&mut self.source, &parent.path);
                    if node_dialect(envelope, dialect) == dialect && dialect != GRAMLOT {
                        None
                    } else {
                        return Err(has_no_element(dialect, &parent.tag));
                    }
                }
            },
        };
        let child_info =
            get_schema_info(dialect, node_tag).ok_or_else(|| has_no_element(dialect, node_tag))?;
        // Python validates the parent tags here (`_validate_parent_tags`): not translated.
        if !attr.contains_key("_meta") {
            if let Some(meta) = &child_info.meta {
                attr.insert("_meta".into(), Value::from(meta.clone()));
            }
        }
        if !attr.contains_key("ns") {
            if let Some(ns) = &child_info.ns {
                attr.insert("ns".into(), Value::from(ns.as_str()));
            }
        }
        let parent_path = build_where
            .map(|parent| parent.path.clone())
            .unwrap_or_default();
        let collection_key = parent_check.and_then(|(_, info)| info.collection_key.as_deref());
        let label = if let Some(collection_key) = collection_key {
            if node_label.is_some() {
                return Err(format!(
                    "'{node_tag}': node_label is not allowed in a collection (parent declares \
                     collection_key='{collection_key}'); the natural key is the label"
                ));
            }
            let label = resolve_collection_key(collection_key, node_tag, &attr)?;
            if bag_at(&mut self.source, &parent_path)
                .get_node(&label)
                .is_some()
            {
                return Err(format!(
                    "duplicate collection key '{label}' among '{node_tag}' siblings"
                ));
            }
            label
        } else if let Some((parent, info)) =
            parent_check.filter(|(_, info)| is_singleton(info, node_tag))
        {
            let _ = info;
            if node_label.is_some() {
                return Err(format!(
                    "'{node_tag}': node_label is not allowed on a singleton (its parent declares it at \
                     most once); the tag is the label"
                ));
            }
            if bag_at(&mut self.source, &parent_path)
                .get_node(node_tag)
                .is_some()
            {
                return Err(format!(
                    "'{node_tag}' is declared at most once in '{}' and is already present",
                    parent.tag
                ));
            }
            node_tag.to_owned()
        } else {
            match node_label.take().or_else(|| child_info.node_label.clone()) {
                Some(label) => label,
                None => auto_label(bag_at(&mut self.source, &parent_path), node_tag),
            }
        };
        let position = node_position.as_ref().and_then(text).unwrap_or(">");
        let bag = bag_at(&mut self.source, &parent_path);
        let options = WriteOptions {
            attrs: Some(attr),
            position,
            ..WriteOptions::default()
        };
        bag.set_item_with(&label, node_value, options)
            .map_err(|e| format!("{e:?}"))?;
        bag.get_node_mut(&label)
            .expect("the node just set")
            .node_tag = Some(node_tag.to_owned());
        // Python validates the children tags here (`_validate_sub_tags`): not translated.
        let mut path = parent_path;
        path.push(label);
        Ok(SourceNode {
            path,
            tag: node_tag.to_owned(),
            dialect: dialect.to_owned(),
        })
    }

    /// GramlotBuilder `_command_on_node` over genro-builders `_command_on_node`: add a child to a
    /// node. A scalar parent is kept intact if the insertion fails; its value becomes the mixed
    /// text `_text`.
    fn command_on_node(
        &mut self,
        node: &SourceNode,
        child_tag: &str,
        node_value: Value,
        attrs: Attrs,
    ) -> Result<SourceNode> {
        let target = node_at(&mut self.source, &node.path);
        let original_value = target.value.clone();
        let original_attrs = target.attrs.clone();
        if !matches!(target.value, Value::Bag(_)) {
            target.value = Value::Bag(Bag::with_class(source_class()));
        }
        let result = self.wrapper(Some(node), &node.dialect, child_tag, node_value, attrs);
        let target = node_at(&mut self.source, &node.path);
        match result {
            Err(error) => {
                target.value = original_value;
                target.attrs = original_attrs;
                Err(error)
            }
            Ok(child) => {
                if !original_value.is_null() && !matches!(original_value, Value::Bag(_)) {
                    target.attrs.entry("_text".into()).or_insert(original_value);
                }
                Ok(child)
            }
        }
    }

    /// Python `node.set_attr(attributes)`: update the attributes of a node; a None value removes
    /// the attribute (`_remove_null_attributes`).
    pub fn set_attr(&mut self, node: &SourceNode, attributes: Attrs) {
        let target = node_at(&mut self.source, &node.path);
        for (name, value) in attributes {
            if value.is_null() {
                target.attrs.shift_remove(&name);
            } else {
                target.attrs.insert(name, value);
            }
        }
    }

    /// The child of `parent` with `label`.
    fn existing_child(&mut self, parent: &SourceNode, label: &str) -> SourceNode {
        let mut path = parent.path.clone();
        path.push(label.to_owned());
        let node = node_at(&mut self.source, &path);
        let tag = node.node_tag.clone().unwrap_or_default();
        let dialect = node_dialect(node, &parent.dialect);
        SourceNode { path, tag, dialect }
    }

    fn children_of(&mut self, node: &SourceNode) -> Vec<(String, Option<String>, Attrs)> {
        match &node_at(&mut self.source, &node.path).value {
            Value::Bag(children) => children
                .nodes()
                .iter()
                .map(|child| {
                    (
                        child.label.clone(),
                        child.node_tag.clone(),
                        child.attrs.clone(),
                    )
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// GramlotBuilderBagNode `__getattr__` of a framePane for `top`, `bottom`, `left`, `right`
    /// and `center`: the region contentPane, created on first use.
    pub fn frame_region(&mut self, frame: &SourceNode, name: &str) -> Result<SourceNode> {
        let existing = self.children_of(frame).into_iter().find(|(_, tag, attrs)| {
            tag.as_deref() == Some("contentPane") && attrs.get("region") == Some(&Value::from(name))
        });
        if let Some((label, _, _)) = existing {
            return Ok(self.existing_child(frame, &label));
        }
        let mut region = attrs([("region", name.into()), ("node_label", name.into())]);
        if name != "center" {
            region.insert("display".into(), "flex".into());
            let direction = if matches!(name, "top" | "bottom") {
                "column"
            } else {
                "row"
            };
            region.insert("flex_direction".into(), direction.into());
        }
        self.call(Some(frame), "contentPane", Value::default(), region)
    }

    /// GramlotBuilderBagNode `__getattr__` of a framePane for `grid`: the central grid.
    pub fn frame_grid_node(&mut self, frame: &SourceNode) -> Result<SourceNode> {
        let center = self
            .children_of(frame)
            .into_iter()
            .find(|(label, _, _)| label == "center");
        let grid = center.and_then(|(label, _, _)| {
            let center = self.existing_child(frame, &label);
            let found = self
                .children_of(&center)
                .into_iter()
                .find(|(label, _, _)| label == "grid");
            found
                .filter(|(_, tag, _)| tag.as_deref() == Some("grid"))
                .map(|_| self.existing_child(&center, "grid"))
        });
        grid.ok_or_else(|| "This frame has no central grid".into())
    }

    /// GramlotBuilderBagNode `__getattr__` of a dialog or floatingPane for `frame`: its framePane.
    fn window_frame(&mut self, window: &SourceNode) -> Result<SourceNode> {
        let children = self.children_of(window);
        if !children.is_empty() {
            if children.len() != 1 || children[0].1.as_deref() != Some("framePane") {
                return Err("A window requires exactly one framePane".into());
            }
            return Ok(self.existing_child(window, &children[0].0));
        }
        self.call(
            Some(window),
            "framePane",
            Value::default(),
            attrs([("node_label", "frame".into())]),
        )
    }

    /// Python `htmlEditor`: a framePane with the htmlEditorCanvas in its center and the htmlEditor
    /// toolbar in top.bar. `toolbar` is true (the standard toolbar), false (no toolbar) or the list of
    /// toolbar entries: group names, command names and "-".
    pub fn html_editor(
        &mut self,
        parent: Option<&SourceNode>,
        mut attrs: Attrs,
    ) -> Result<SourceNode> {
        let toolbar = attrs.shift_remove("toolbar").unwrap_or(Value::from(true));
        let toolbar =
            self.editor_toolbar_option("htmlEditor", toolbar, &HTML_EDITOR, HTML_EDITOR_TOOLBAR)?;
        self.editor_frame(parent, "htmlEditor", "htmlEditorCanvas", toolbar, attrs)
    }

    /// Python `markdownEditor`: as `html_editor`, with the markdownEditorCanvas.
    pub fn markdown_editor(
        &mut self,
        parent: Option<&SourceNode>,
        mut attrs: Attrs,
    ) -> Result<SourceNode> {
        let toolbar = attrs.shift_remove("toolbar").unwrap_or(Value::from(true));
        let toolbar = self.editor_toolbar_option(
            "markdownEditor",
            toolbar,
            &MARKDOWN_EDITOR,
            MARKDOWN_EDITOR_TOOLBAR,
        )?;
        self.editor_frame(
            parent,
            "markdownEditor",
            "markdownEditorCanvas",
            toolbar,
            attrs,
        )
    }

    /// Python `_editor_toolbar_option`: the toolbar of an editor frame for its `toolbar` option
    /// (editor and entries), or None for no toolbar.
    fn editor_toolbar_option(
        &self,
        owner: &str,
        toolbar: Value,
        editor: &'static Editor,
        standard: &'static [&'static str],
    ) -> Result<Option<(&'static Editor, Vec<String>)>> {
        match toolbar {
            Value::Scalar(TytxValue::Bool(true)) => Ok(Some((
                editor,
                standard.iter().map(|entry| (*entry).to_owned()).collect(),
            ))),
            Value::Scalar(TytxValue::Bool(false)) => Ok(None),
            Value::List(entries) => Ok(Some((
                editor,
                entries
                    .iter()
                    .map(|entry| text(entry).unwrap_or_default().to_owned())
                    .collect(),
            ))),
            _ => Err(format!("{owner} toolbar requires a boolean or a list")),
        }
    }

    /// Python `_editor_frame`: compose an editor frame: a framePane, the canvas as frame target in
    /// its center (node `canvas`) and the toolbar in top.bar. Canvas parameters go to the canvas;
    /// `canvas_`/`frame_` force any attribute.
    fn editor_frame(
        &mut self,
        parent: Option<&SourceNode>,
        owner: &str,
        canvas_tag: &str,
        toolbar: Option<(&'static Editor, Vec<String>)>,
        options: Attrs,
    ) -> Result<SourceNode> {
        for tag in ["framePane", canvas_tag] {
            if self.schema_tag(tag).is_none() {
                return Err(format!("{owner} requires the {tag} collection"));
            }
        }
        let (frame_attrs, routed) = self.frame_route(
            options,
            owner,
            canvas_tag,
            "canvas_",
            EDITOR_FRAME_COMPOSED,
            &[],
        )?;
        let mut canvas_attrs = routed;
        for (name, value) in [
            ("node_label", Value::from("canvas")),
            ("frameTarget", true.into()),
            ("height", "100%".into()),
            ("box_height", "100%".into()),
        ] {
            canvas_attrs.insert(name.into(), value);
        }
        // Python validates the canvas attributes here (`_validate_call_args`): not translated.
        let mut frame_pane = Attrs::from([("height".to_owned(), Value::from("400px"))]);
        frame_pane.extend(frame_attrs);
        let frame = self.call(parent, "framePane", Value::default(), frame_pane)?;
        let center = self.frame_region(&frame, "center")?;
        self.call(Some(&center), canvas_tag, Value::default(), canvas_attrs)?;
        if let Some((editor, entries)) = toolbar {
            let top = self.frame_region(&frame, "top")?;
            let bar = self.call(
                Some(&top),
                "menu",
                Value::default(),
                attrs([
                    ("presentation", "bar".into()),
                    ("node_label", "bar".into()),
                    ("aria_label", "Editor toolbar".into()),
                    ("labelPosition", "tooltip".into()),
                ]),
            )?;
            self.editor_toolbar(&bar, editor, &entries)?;
        }
        Ok(frame)
    }

    /// Python `editor_toolbar`: compose the toolbar of an editor frame in `bar`, a
    /// `menu(presentation="bar")` Source node.
    ///
    /// `entries` is the ordered toolbar: a group name, a command name or "-". A group is a segment
    /// of its own; consecutive command names form one segment; "-" ends a segment. One divider
    /// separates two segments. A submenu command shows one line for each choice.
    pub fn editor_toolbar(
        &mut self,
        bar: &SourceNode,
        editor: &Editor,
        entries: &[String],
    ) -> Result<()> {
        let namespace = editor.namespace;
        let mut segments: Vec<Vec<String>> = vec![Vec::new()];
        for entry in entries {
            if entry == "-" {
                segments.push(Vec::new());
            } else if let Some(group) = lookup(editor.groups, entry) {
                segments.push(group.iter().map(|name| (*name).to_owned()).collect());
                segments.push(Vec::new());
            } else if lookup(editor.commands, entry).is_some() {
                segments
                    .last_mut()
                    .expect("one segment at least")
                    .push(entry.clone());
            } else {
                return Err(format!("{namespace} toolbar: unknown entry '{entry}'"));
            }
        }
        let filled: Vec<Vec<String>> = segments
            .into_iter()
            .filter(|segment| !segment.is_empty())
            .collect();
        if filled.is_empty() {
            return Err(format!("{namespace} toolbar: no command"));
        }
        let names: Vec<&String> = filled.iter().flatten().collect();
        let repeated = names
            .iter()
            .enumerate()
            .find(|(index, name)| names.iter().position(|n| n == *name) != Some(*index));
        if let Some((_, name)) = repeated {
            return Err(format!("{namespace} toolbar: '{name}' is given twice"));
        }
        for (index, segment) in filled.iter().enumerate() {
            if index > 0 {
                self.call(
                    Some(bar),
                    "menuline",
                    "-".into(),
                    attrs([("node_label", format!("divider_{index}").into())]),
                )?;
            }
            for name in segment {
                let Some((parameter, list)) = lookup(editor.submenus, name) else {
                    self.call(
                        Some(bar),
                        "menuline",
                        Value::default(),
                        attrs([
                            ("command", format!("{namespace}:{name}").into()),
                            ("node_label", name.as_str().into()),
                        ]),
                    )?;
                    continue;
                };
                let definition = lookup(editor.commands, name).expect("a command");
                let line = self.call(
                    Some(bar),
                    "menuline",
                    Value::default(),
                    attrs([
                        ("caption", definition.label.into()),
                        ("icon", definition.icon.into()),
                        ("node_label", name.as_str().into()),
                    ]),
                )?;
                let menu = self.call(Some(&line), "menu", Value::default(), Attrs::new())?;
                for (key, (caption, icon)) in lookup(editor.choices, list)
                    .expect("a list of choices")
                    .iter()
                {
                    let mut line = attrs([
                        ("command", format!("{namespace}:{name}").into()),
                        ("caption", (*caption).into()),
                        (
                            "parameters",
                            Value::Object(attrs([(parameter, (*key).into())])),
                        ),
                        ("node_label", (*key).into()),
                    ]);
                    if let Some(icon) = icon {
                        line.insert("icon".into(), (*icon).into());
                    }
                    self.call(Some(&menu), "menuline", Value::default(), line)?;
                }
            }
        }
        Ok(())
    }

    /// Python `frameGrid`: compose a real framePane with one central, command-target grid.
    pub fn frame_grid(
        &mut self,
        parent: Option<&SourceNode>,
        mut attrs_in: Attrs,
    ) -> Result<SourceNode> {
        let mut take = |name: &str| attrs_in.shift_remove(name);
        let required = |value: Option<Value>, name: &str| {
            value.ok_or_else(|| {
                format!("frameGrid() missing 1 required keyword-only argument: '{name}'")
            })
        };
        let storepath = required(take("storepath"), "storepath")?;
        let row_mode = required(take("rowMode"), "rowMode")?;
        let structpath = take("structpath").filter(|value| !value.is_null());
        let search_on = take("searchOn").unwrap_or(false.into());
        let search_help = take("searchHelp").unwrap_or(false.into());
        let chart = take("chart").unwrap_or(false.into());
        let export = take("export").unwrap_or(false.into());
        let print_rows = take("printRows").unwrap_or(false.into());
        let advanced_tools = take("advancedTools").unwrap_or(false.into());
        let addrow = take("addrow").unwrap_or(false.into());
        let addrow_defaults = take("addrow_defaults").filter(|value| !value.is_null());
        let addrow_label = take("addrow_label").filter(|value| !value.is_null());
        let duprow = take("duprow").unwrap_or(false.into());
        let delrow = take("delrow").unwrap_or(false.into());
        let delrow_label = take("delrow_label").filter(|value| !value.is_null());
        let gridsemaphore = take("gridsemaphore").unwrap_or(false.into());
        let configurable = take("configurable").unwrap_or(false.into());
        let palette = take("configuratorPalette").unwrap_or(false.into());
        let groupable = take("groupable").unwrap_or(false.into());
        if boolean(&groupable) == Some(true) {
            let table = take("table");
            if !table
                .as_ref()
                .and_then(text)
                .is_some_and(|name| !name.trim().is_empty())
                || !truthy(attrs_in.get("datapath"))
            {
                return Err("A groupable frameGrid requires table and datapath".into());
            }
        }
        let mut attrs = attrs_in;
        for tag in ["framePane", "grid"] {
            if self.schema_tag(tag).is_none() {
                return Err(format!("frameGrid requires the {tag} collection"));
            }
        }
        let is_false = |value: &Value| boolean(value) == Some(false);
        let picker = Self::frame_grid_picker(&mut attrs)?;
        let picker_disabled = attrs.get("disabled").cloned();
        let mut chart_options = object_extract(&mut attrs, "chart_*");
        let (mut attrs, routed) = self.frame_grid_route(attrs)?;
        let mut given = vec!["storepath", "rowMode"];
        if structpath.is_some() {
            given.push("structpath");
        }
        if let Some(twice) = routed.keys().find(|name| given.contains(&name.as_str())) {
            return Err(format!("frameGrid: '{twice}' is given twice"));
        }
        if !is_false(&chart) {
            let chart_type = text(&chart);
            if boolean(&chart) != Some(true) && chart_type.is_none_or(str::is_empty) {
                return Err("chart requires a boolean or chart type".into());
            }
            if !truthy(attrs.get("datapath")) {
                return Err("A chart frameGrid requires its own datapath".into());
            }
            if self.schema_tag("chartPane").is_none() {
                return Err("frameGrid requires the chartPane collection".into());
            }
            if let Some(chart_type) = chart_type {
                chart_options.insert("chartType".into(), chart_type.into());
            }
        } else if !chart_options.is_empty() {
            return Err("chart_* options require chart".into());
        }
        let export_formats = Self::frame_grid_export_formats(&export)?;
        for (name, value) in [
            ("printRows", &print_rows),
            ("advancedTools", &advanced_tools),
            ("addrow", &addrow),
            ("duprow", &duprow),
            ("gridsemaphore", &gridsemaphore),
            ("groupable", &groupable),
            ("configurable", &configurable),
            ("configuratorPalette", &palette),
        ] {
            if boolean(value).is_none() {
                return Err(format!("frameGrid {name} requires a boolean"));
            }
        }
        if boolean(&delrow).is_none() && text(&delrow) != Some("row") {
            return Err("frameGrid delrow requires a boolean or row".into());
        }
        if addrow_defaults.is_some()
            && (boolean(&addrow) != Some(true)
                || !matches!(addrow_defaults, Some(Value::Object(_))))
        {
            return Err("addrow_defaults requires addrow and a mapping".into());
        }
        if boolean(&gridsemaphore) == Some(true) {
            if !truthy(attrs.get("datapath")) {
                return Err("A gridsemaphore frameGrid requires its own datapath".into());
            }
            if self.schema_tag("editingStatus").is_none() {
                return Err("frameGrid requires the editingStatus collection".into());
            }
            attrs.insert("form".into(), true.into());
        }
        // Legacy frameGrid default: the current row identity at .selectedId of the frame's own datapath.
        let mut grid_attrs = self::attrs([
            ("storepath", storepath.clone()),
            ("rowMode", row_mode.clone()),
            ("node_label", "grid".into()),
            ("frameTarget", true.into()),
            ("height", "100%".into()),
            ("width", "100%".into()),
        ]);
        if truthy(attrs.get("datapath")) {
            grid_attrs.insert("selectedId".into(), "^.selectedId".into());
        }
        grid_attrs.extend(routed);
        if picker.is_some() {
            if grid_attrs.contains_key("onDrop") {
                return Err("picker requires the grid drop target".into());
            }
            grid_attrs.extend(self::attrs([
                ("dropTarget", true.into()),
                ("dropTypes", "picker".into()),
                ("dropTags", format!("picker_{}", uuid4_hex()).into()),
                ("dropEffect", "copy".into()),
                ("onDrop", "gridPicker.drop".into()),
            ]));
        }
        if text(&delrow) == Some("row") {
            grid_attrs.insert("delrow".into(), "row".into());
            if let Some(label) = &delrow_label {
                grid_attrs.insert("delrow_label".into(), label.clone());
            }
        }
        if !is_false(&chart) {
            grid_attrs.insert("nodeId".into(), uuid4_hex().into());
        }
        if let Some(structpath) = structpath {
            grid_attrs.insert("structpath".into(), structpath);
        }
        // Python validates the grid and searchBox attributes here (`_validate_call_args`): not translated.
        let frame = self.call(parent, "framePane", Value::default(), attrs)?;
        let center = self.frame_region(&frame, "center")?;
        let grid_node_id = grid_attrs.get("nodeId").cloned();
        let drag_tag = format!("columns_{}", uuid4_hex());
        if boolean(&groupable) == Some(true) {
            grid_attrs.extend(self::attrs([
                ("draggable", true.into()),
                ("dragTags", drag_tag.clone().into()),
                ("onDrag", "gridFields.header".into()),
                ("effectAllowed", "copyMove".into()),
            ]));
        }
        self.call(Some(&center), "grid", Value::default(), grid_attrs)?;
        let top = self.frame_region(&frame, "top")?;
        let bar = self.call(
            Some(&top),
            "menu",
            Value::default(),
            self::attrs([
                ("presentation", "bar".into()),
                ("node_label", "bar".into()),
                ("aria_label", "Grid toolbar".into()),
                ("class", "gramlot-grid-toolbar".into()),
            ]),
        )?;
        if boolean(&groupable) == Some(true) {
            self.group_panel(&frame, &bar, &drag_tag)?;
        }
        if !is_false(&search_on) {
            let line = self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([
                    ("group", true.into()),
                    ("node_label", "search".into()),
                    ("class", "gramlot-grid-search".into()),
                ]),
            )?;
            self.call(
                Some(&line),
                "searchBox",
                Value::default(),
                self::attrs([("searchOn", search_on), ("searchHelp", search_help)]),
            )?;
        }
        if boolean(&configurable) == Some(true) {
            self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:configurable".into()),
                    ("node_label", "configurable".into()),
                    ("labelPosition", "tooltip".into()),
                ]),
            )?;
        }
        if boolean(&palette) == Some(true) {
            self.grid_view_menu(&bar)?;
        }
        if let Some(parameters) = picker {
            let mut line = self::attrs([
                ("command", "grid:picker".into()),
                ("node_label", "picker".into()),
                ("parameters", Value::Object(parameters)),
            ]);
            if let Some(disabled) = picker_disabled {
                line.insert("disabled".into(), disabled);
            }
            self.call(Some(&bar), "menuline", Value::default(), line)?;
        }
        if boolean(&addrow) == Some(true) {
            let mut line = self::attrs([
                ("command", "grid:addrow".into()),
                ("node_label", "addrow".into()),
                ("class", "button--standard".into()),
            ]);
            if let Some(label) = addrow_label {
                line.insert("caption".into(), label);
            }
            if let Some(defaults) = addrow_defaults {
                line.insert(
                    "parameters".into(),
                    Value::Object(self::attrs([("defaults", defaults)])),
                );
            }
            self.call(Some(&bar), "menuline", Value::default(), line)?;
        }
        if boolean(&duprow) == Some(true) {
            self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:duprow".into()),
                    ("node_label", "duprow".into()),
                ]),
            )?;
        }
        if boolean(&delrow) == Some(true) {
            let mut line = self::attrs([
                ("command", "grid:delrow".into()),
                ("node_label", "delrow".into()),
                ("disabled", true.into()),
                ("class", "button--standard".into()),
            ]);
            if let Some(label) = delrow_label {
                line.insert("caption".into(), label);
            }
            self.call(Some(&bar), "menuline", Value::default(), line)?;
        }
        // One Export command: its dialog lists the formats (legacy export slot with ask).
        let export_line = |builder: &mut Self, parent: &SourceNode| {
            let formats = Value::List(
                export_formats
                    .iter()
                    .map(|format| Value::from(format.as_str()))
                    .collect(),
            );
            builder.call(
                Some(parent),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:export".into()),
                    ("labelPosition", "tooltip".into()),
                    ("node_label", "export".into()),
                    (
                        "parameters",
                        Value::Object(self::attrs([("formats", formats)])),
                    ),
                ]),
            )
        };
        if !export_formats.is_empty() {
            export_line(self, &bar)?;
        }
        let print_line = |builder: &mut Self, parent: &SourceNode| {
            builder.call(
                Some(parent),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:printRows".into()),
                    ("node_label", "printRows".into()),
                ]),
            )
        };
        if boolean(&print_rows) == Some(true) {
            print_line(self, &bar)?;
        }
        if boolean(&advanced_tools) == Some(true) {
            let line = self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([
                    ("caption", "Advanced tools".into()),
                    ("icon", "list".into()),
                    ("labelPosition", "tooltip".into()),
                    ("node_label", "advancedTools".into()),
                ]),
            )?;
            let tools = self.call(Some(&line), "menu", Value::default(), Attrs::new())?;
            self.call(
                Some(&tools),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:lineNumbers".into()),
                    ("node_label", "lineNumbers".into()),
                ]),
            )?;
            if !export_formats.is_empty() {
                export_line(self, &tools)?;
            }
            if boolean(&print_rows) == Some(true) {
                print_line(self, &tools)?;
            }
        }
        if boolean(&gridsemaphore) == Some(true) {
            let line = self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([("group", true.into()), ("node_label", "semaphore".into())]),
            )?;
            self.call(Some(&line), "editingStatus", Value::default(), Attrs::new())?;
        }
        if !is_false(&chart) {
            self.call(
                Some(&bar),
                "menuline",
                Value::default(),
                self::attrs([
                    ("command", "grid:chart".into()),
                    ("labelPosition", "tooltip".into()),
                    ("node_label", "chart".into()),
                ]),
            )?;
            let center = self.frame_region(&frame, "center")?;
            let window = self.call(
                Some(&center),
                "floatingPane",
                Value::default(),
                self::attrs([
                    ("title", "Chart".into()),
                    ("open", "^._chart.open".into()),
                    ("width", "820px".into()),
                    ("height", "560px".into()),
                    ("movable", true.into()),
                    ("resizable", true.into()),
                    ("maximizable", true.into()),
                    ("node_label", "chartWindow".into()),
                ]),
            )?;
            let window_frame = self.window_frame(&window)?;
            let window_center = self.frame_region(&window_frame, "center")?;
            let config_defaults = Bag::from_value(Value::Object(chart_options), true)
                .map_err(|e| format!("{e:?}"))?;
            self.call(
                Some(&window_center),
                "chartPane",
                Value::default(),
                self::attrs([
                    ("storepath", storepath),
                    ("rowMode", row_mode),
                    ("gridId", grid_node_id.unwrap_or_default()),
                    ("configpath", "._chart".into()),
                    ("configDefaults", Value::Bag(config_defaults)),
                    ("height", "100%".into()),
                ]),
            )?;
        }
        Ok(frame)
    }

    fn group_panel(&mut self, frame: &SourceNode, bar: &SourceNode, drag_tag: &str) -> Result<()> {
        self.call(
            Some(bar),
            "menuline",
            Value::default(),
            attrs([
                ("node_label", "groupable".into()),
                ("icon", "panel-left".into()),
                ("caption", "Grouped view".into()),
                ("labelPosition", "tooltip".into()),
                ("checked", "^._groups.open".into()),
                (
                    "action",
                    "this.SET('._groups.open', !this.GET('._groups.open'))".into(),
                ),
            ]),
        )?;
        let left = self.frame_region(frame, "left")?;
        self.set_attr(
            &left,
            attrs([
                ("width", "min(590px, 48vw)".into()),
                ("splitter", true.into()),
                ("hidden", "^._groups.open:=!{}".into()),
            ]),
        );
        let pane = self.call(
            Some(&left),
            "div",
            Value::default(),
            attrs([
                ("datapath", "._groups".into()),
                ("height", "100%".into()),
                ("min_height", 0.into()),
            ]),
        )?;
        let mut cells = Bag::new();
        for (f, n, t, w) in [
            ("dimension", "Group", "T", "70%"),
            ("nrows", "Count", "L", "30%"),
        ] {
            let mut cell = BagNode::new(f.to_string(), Value::default());
            cell.attrs = attrs([
                ("tag", "cell".into()),
                ("field", f.into()),
                ("name", n.into()),
                ("width", w.into()),
                ("dtype", t.into()),
            ]);
            cells.append_node(cell);
        }
        let mut structure = Bag::new();
        structure
            .set_item("view_0.rows_0", cells)
            .map_err(|e| e.to_string())?;
        structure
            .set_item("info.columnsets", Bag::new())
            .map_err(|e| e.to_string())?;
        for (path, value) in [(".structure", structure), (".rows", Bag::new())] {
            self.call(
                Some(&pane),
                "dataSetter",
                Value::default(),
                attrs([("destination_path", path.into()), ("value", value.into())]),
            )?;
        }
        for (path, key) in [
            (".rows", "selection_groups"),
            (".structure", "selection_group_structure"),
            (".rows_meta", "selection_group_metadata"),
            (".state", "selection_group_state"),
            (".error", "selection_group_error"),
            (".window", "selection_group_window"),
        ] {
            self.call(
                Some(&pane),
                "dataBinder",
                Value::default(),
                attrs([
                    ("destination_path", path.into()),
                    ("server_path", key.into()),
                ]),
            )?;
        }
        self.call(
            Some(&pane),
            "dataController",
            Value::default(),
            attrs([
                (
                    "script",
                    "if(reason) gramlot.toast('Grouped view: check fields and aggregation.')"
                        .into(),
                ),
                ("reason", "^.error".into()),
            ]),
        )?;
        let sub = self.frame_grid(
            Some(&pane),
            attrs([
                ("storepath", ".rows".into()),
                ("structpath", ".structure".into()),
                ("rowMode", "attributes".into()),
                ("height", "100%".into()),
                ("width", "100%".into()),
            ]),
        )?;
        let grid = self.frame_grid_node(&sub)?;
        self.set_attr(&grid,attrs([("selectedPkeys","^.keys".into()),("selectionMode","multi".into()),("windowInfo","^.window".into()),("viewport","^.viewport".into()),("dropTarget",true.into()),("dropTags",drag_tag.into()),("dropTypes","groupfield".into()),("dropEffect","copy".into()),("onDrop","gridFields.group".into()),("selfsubscribe_onToggleBranch","if(p_0.opened) gramlot.publish({topic:'selection_branch',server:true},{path:p_0.path})".into())]));
        let top = self.frame_region(&sub, "top")?;
        let menu = self.existing_child(&top, "bar");
        for (caption, action, checked) in [
            ("Flat", "gridFields.flat", "^.state.tree:=!{}"),
            ("Hierarchical", "gridFields.tree", "^.state.tree"),
            ("Count", "gridFields.counter", "^.state.counter"),
        ] {
            self.call(
                Some(&menu),
                "menuline",
                Value::default(),
                attrs([
                    ("caption", caption.into()),
                    ("action", action.into()),
                    ("checked", checked.into()),
                ]),
            )?;
        }
        self.grid_view_menu(&menu)?;
        self.call(Some(&pane),"dataController",Value::default(),attrs([("script","if(active) gramlot.publish({topic:'selection_branch',server:true},{keys:opened && keys || []})".into()),("keys","^.keys".into()),("opened","^.open".into()),("active","^.rows_meta".into()),("_delay",100.into())]))?;
        self.call(Some(&pane),"dataController",Value::default(),attrs([("script","if(v && win) gramlot.publish({topic:'selection_branch',server:true},{start:v.start,count:v.count,revision:win.getItem('revision')})".into()),("v","^.viewport".into()),("win","=.window".into()),("_delay",35.into())]))?;
        self.call(
            Some(&pane),
            "dataController",
            Value::default(),
            attrs([
                ("func", "gridFields.reorder".into()),
                ("cells", "^.structure.view_0.rows_0".into()),
                ("state", "=.state".into()),
                ("_delay", 80.into()),
            ]),
        )?;
        Ok(())
    }

    fn grid_view_menu(&mut self, menu: &SourceNode) -> Result<()> {
        let settings = self.call(
            Some(menu),
            "menuline",
            Value::default(),
            attrs([
                ("caption", "Grid configurator".into()),
                ("node_label", "configuratorPalette".into()),
                ("icon", "settings".into()),
                ("labelPosition", "tooltip".into()),
            ]),
        )?;
        let views = self.call(Some(&settings), "menu", Value::default(), Attrs::new())?;
        for (caption, action, icon) in [
            ("Edit", "edit", "edit"),
            ("Save view", "save", "save"),
            ("Load view", "load", "folder"),
            ("Delete view", "delete", "delete"),
        ] {
            self.call(
                Some(&views),
                "menuline",
                Value::default(),
                attrs([
                    ("command", "grid:configuratorPalette".into()),
                    ("caption", caption.into()),
                    ("node_label", action.into()),
                    ("icon", icon.into()),
                    (
                        "parameters",
                        Value::Object(attrs([("action", action.into())])),
                    ),
                ]),
            )?;
        }
        Ok(())
    }

    fn frame_grid_picker(attrs: &mut Attrs) -> Result<Option<Attrs>> {
        let mut options = object_extract(attrs, "picker_*");
        let Some(target) = attrs.shift_remove("picker").filter(|v| !v.is_null()) else {
            return if options.is_empty() {
                Ok(None)
            } else {
                Err("picker options require picker".into())
            };
        };
        let present = |v: &Value| text(v).is_some_and(|s| !s.trim().is_empty());
        if !present(&target)
            || !["storepath", "identifier", "columns"]
                .iter()
                .all(|k| options.get(*k).is_some_and(present))
        {
            return Err("picker requires a target, storepath, identifier and columns".into());
        }
        if options.keys().any(|k| {
            !matches!(
                k.as_str(),
                "storepath"
                    | "identifier"
                    | "columns"
                    | "searchOn"
                    | "filter"
                    | "defaults"
                    | "mapping"
                    | "nodup"
            )
        }) {
            return Err("Unknown picker option".into());
        }
        if options.get("nodup").is_some_and(|v| boolean(v).is_none()) {
            return Err("picker_nodup requires a boolean".into());
        }
        options.insert("target".into(), target);
        Ok(Some(options))
    }

    /// Python `_frame_grid_export_formats`: `export` is true for every format, false for none, or a
    /// comma-separated list such as "csv,json".
    fn frame_grid_export_formats(export: &Value) -> Result<Vec<String>> {
        if let Some(flag) = boolean(export) {
            return Ok(if flag {
                EXPORT_FORMATS
                    .iter()
                    .map(|format| (*format).to_owned())
                    .collect()
            } else {
                Vec::new()
            });
        }
        let Some(list) = text(export).filter(|list| !list.trim().is_empty()) else {
            return Err("frameGrid export requires a boolean or a list of formats".into());
        };
        let formats: Vec<String> = list.split(',').map(|item| item.trim().to_owned()).collect();
        if let Some(unknown) = formats
            .iter()
            .find(|item| !EXPORT_FORMATS.contains(&item.as_str()))
        {
            return Err(format!(
                "frameGrid export format '{unknown}' is not one of {}",
                EXPORT_FORMATS.join(", ")
            ));
        }
        Ok(formats)
    }

    /// Python `_frame_grid_route`: split frameGrid keywords: unprefixed grid parameters go to the
    /// grid, `grid_`/`frame_` force any attribute.
    fn frame_grid_route(&self, attrs: Attrs) -> Result<(Attrs, Attrs)> {
        self.frame_route(
            attrs,
            "frameGrid",
            "grid",
            "grid_",
            FRAME_GRID_COMPOSED,
            FRAME_GRID_PARAMETERS,
        )
    }

    /// Python `_frame_route`: split the keywords of a frame composite between the frame and its
    /// central `tag`. Unprefixed parameters of `tag` go to it; `prefix` and `frame_` force any
    /// attribute. `composed` names are set by the composite; `parameters` are its own keywords.
    fn frame_route(
        &self,
        attrs: Attrs,
        owner: &str,
        tag: &str,
        prefix: &str,
        composed: &[&str],
        parameters: &[&str],
    ) -> Result<(Attrs, Attrs)> {
        let declared = |name: &str| -> Vec<String> {
            get_schema_info(GRAMLOT, name)
                .map(|info| info.declared_names.clone())
                .unwrap_or_default()
        };
        let frame_declared = declared("framePane");
        let source =
            |name: &str| FRAMEWORK_ATTRIBUTES.contains(&name) || META_ATTRIBUTES.contains(&name);
        // A name the frame also accepts stays on the frame unless forced with the prefix.
        let routed_names: Vec<String> = declared(tag)
            .into_iter()
            .filter(|name| {
                !frame_declared.contains(name)
                    && !source(name)
                    && !composed.contains(&name.as_str())
                    && !parameters.contains(&name.as_str())
            })
            .collect();
        // A declared parameter family (grid selected_<field>); most elements declare none.
        let pattern = get_schema_info(GRAMLOT, tag)
            .and_then(|info| info.meta_value("parameterPattern"))
            .and_then(|pattern| pattern.as_str())
            .map(|pattern| Regex::new(pattern).map_err(|e| e.to_string()))
            .transpose()?;
        let excluded =
            |name: &str| frame_declared.iter().any(|declared| declared == name) || source(name);
        let (mut frame, mut child) = (Attrs::new(), Attrs::new());
        for (key, value) in attrs {
            let (name, to_child) = if let Some(name) = key.strip_prefix(prefix) {
                if composed.contains(&name) {
                    return Err(format!("{owner}: '{key}' is composed by {owner}"));
                }
                (name.to_owned(), true)
            } else if let Some(name) = key.strip_prefix("frame_") {
                (name.to_owned(), false)
            } else {
                let by_pattern = pattern
                    .as_ref()
                    .is_some_and(|pattern| pattern.is_match(&key))
                    && !excluded(&key);
                let to_child = routed_names.contains(&key) || by_pattern;
                (key, to_child)
            };
            let target = if to_child { &mut child } else { &mut frame };
            if target.contains_key(&name) {
                return Err(format!("{owner}: '{name}' is given twice"));
            }
            target.insert(name, value);
        }
        Ok((frame, child))
    }

    /// Python `wire_source`: the Source as it is sent. With an `auth` evaluator, the elements whose
    /// `auth` rule it refuses are left out (`authorized_copy`).
    ///
    /// Python first replaces each Source node given as an attribute value with its reference
    /// (`reference_attributes`). A Rust attribute value is never a Source node: a page gives the
    /// reference descriptor itself (`SourceReference`).
    pub fn wire_source(&self, auth: Option<Auth<'_>>) -> Result<Bag> {
        match auth {
            None => Ok(self.source.clone()),
            Some(auth) => authorized_copy(&self.source, auth),
        }
    }
}

/// genro-builders `_is_singleton`: whether the parent declares `node_tag` at most once.
fn is_singleton(parent_info: &ElementInfo, node_tag: &str) -> bool {
    parent_info.singletons.iter().any(|tag| tag == node_tag)
}

/// genro-builders `_auto_label`: a unique label for a node: tag_0, tag_1, ...
fn auto_label(build_where: &Bag, node_tag: &str) -> String {
    let mut n = 0;
    while build_where.get_node(&format!("{node_tag}_{n}")).is_some() {
        n += 1;
    }
    format!("{node_tag}_{n}")
}

/// genro-builders `_resolve_collection_key`: a collection child's label from its natural key, a
/// `${...}` template over the child's attributes or a single attribute name.
fn resolve_collection_key(key: &str, node_tag: &str, attr: &Attrs) -> Result<String> {
    let value = |name: &str| -> Result<String> {
        match attr.get(name) {
            None => Err(format!(
                "'{node_tag}': collection key needs attribute '{name}', which is missing"
            )),
            Some(value) if value.is_null() => Err(format!(
                "'{node_tag}': collection key needs attribute '{name}', which is missing"
            )),
            Some(value) => Ok(text(value)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{value:?}"))),
        }
    };
    if !key.contains("${") {
        return value(key);
    }
    let pattern = Regex::new(r"\$\{([^}]+)\}").expect("a valid pattern");
    let mut result = String::new();
    let mut last = 0;
    for found in pattern.captures_iter(key) {
        let whole = found.get(0).expect("the match");
        result.push_str(&key[last..whole.start()]);
        result.push_str(&value(&found[1])?);
        last = whole.end();
    }
    result.push_str(&key[last..]);
    Ok(result)
}

/// GramlotBuilderBag `authorized_copy`: a copy of this Source without the elements whose `auth`
/// rule `auth` refuses.
///
/// An element whose `auth` attribute `auth` answers with a code is left out with its subtree; an
/// accepted element is copied without its `auth` attribute (the rule belongs to the server);
/// nested Source branches are copied the same way. A non-string `auth` attribute is an error.
pub fn authorized_copy(bag: &Bag, auth: Auth<'_>) -> Result<Bag> {
    copy_source(bag, auth, None, None)
}

pub(crate) type Translations<'a> = (&'a str, &'a HashMap<String, String>);

fn translate_literal(value: &mut Value, qualified: bool, table: Option<Translations<'_>>) {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"::\[[a-zA-Z]+(?:-[a-zA-Z0-9]+)*(?:/[^\[\]\r\n]+)?\]$").unwrap()
    });
    let Value::Scalar(TytxValue::Str(raw)) = value else {
        return;
    };
    if raw.starts_with(['=', '^']) || raw.trim().is_empty() {
        return;
    }
    if let Some(marker) = MARKER.find(raw) {
        let end = marker.start();
        if let Some(translated) = table
            .and_then(|(_, rows)| rows.get(raw.as_str()))
            .filter(|s| !s.is_empty())
        {
            raw.clone_from(translated);
        } else {
            raw.truncate(end);
        }
    } else if let Some((source, translations)) = table.filter(|_| qualified) {
        if let Some(translated) = translations
            .get(&format!("{raw}::[{source}]"))
            .filter(|s| !s.is_empty())
        {
            raw.clone_from(translated);
        }
    }
}

// Data has no implicit qualification. Project static values without resolving or renaming nodes.
pub(crate) fn localize_data(value: &mut Value, table: Option<Translations<'_>>) {
    match value {
        Value::Scalar(_) => translate_literal(value, false, table),
        Value::Resolver(_) => {}
        Value::List(items) => {
            for item in items {
                localize_data(item, table);
            }
        }
        Value::Object(items) => {
            for item in items.values_mut() {
                localize_data(item, table);
            }
        }
        Value::Bag(bag) => {
            let mut projected = Bag::with_class(bag.wire_class().clone());
            for node in bag.nodes() {
                let mut copy = node.clone();
                localize_data(&mut copy.value, table);
                for attr in copy.attrs.values_mut() {
                    localize_data(attr, table);
                }
                projected.append_node(copy);
            }
            *bag = projected;
        }
    }
}

// Resolve literals while copying authorized Source.
pub(crate) fn copy_source(
    bag: &Bag,
    auth: Auth<'_>,
    translations: Option<Translations<'_>>,
    parent: Option<&serde_json::Value>,
) -> Result<Bag> {
    let mut result = Bag::with_class(bag.wire_class().clone());
    for node in bag.nodes() {
        if let Some(rule) = node.attrs.get("auth") {
            let Some(rule) = text(rule) else {
                return Err(format!(
                    "{} '{}': 'auth' must be a string rule",
                    node.node_tag.as_deref().unwrap_or_default(),
                    node.label
                ));
            };
            if auth(rule).is_some() {
                continue;
            }
        }
        let mut copied = node.clone();
        let info = translations
            .and_then(|_| node.node_tag.as_deref())
            .and_then(|tag| get_schema_info(GRAMLOT, tag));
        let component = info.and_then(|info| info.meta_value("gramlot_component"));
        let qualified = |key: &str| {
            let key = if key == "aria_label" {
                "aria-label"
            } else {
                key
            };
            let spec = component.map(|c| match key {
                "_text" | "aria-label" => &c[key],
                _ => &c["parameters"][key],
            });
            info.and_then(|element| element.intl_parameters.as_ref())
                .is_some_and(|names| names.iter().any(|name| name == key))
                || spec.is_some_and(|s| s["qualification"] == "intl_str")
                || parent.is_some_and(|p| p["childParameters"][key]["qualification"] == "intl_str")
        };
        translate_literal(&mut copied.value, qualified("_text"), translations);
        for (key, value) in copied.attrs.iter_mut() {
            if matches!(value, Value::Bag(_)) {
                localize_data(value, translations);
            } else {
                translate_literal(value, qualified(key), translations);
            }
        }
        if let Value::Bag(branch) = &node.value {
            if branch.wire_class() == &source_class() {
                copied.value = Value::Bag(copy_source(branch, auth, translations, component)?);
            } else {
                localize_data(&mut copied.value, translations);
            }
        }
        copied.attrs.shift_remove("auth");
        result.append_node(copied);
    }
    Ok(result)
}

/// The Source as a `.tytxl` block (Python `builder.wire_source().to_tytxl()`).
pub fn write_source(source: &Bag) -> Result<String> {
    Ok(source.to_tytxl(crate::bag::registry(), None)?.concat())
}

#[cfg(test)]
mod grouped_frame_tests {
    use super::*;
    #[test]
    fn groups_share_the_store_subscription() {
        let mut builder = GramlotBuilder::new();
        builder
            .frame_grid(
                None,
                attrs([
                    ("storepath", ".rows".into()),
                    ("rowMode", "attributes".into()),
                    ("datapath", "orders".into()),
                    ("table", "shop.order".into()),
                    ("groupable", true.into()),
                ]),
            )
            .unwrap();
        let data = write_source(&builder.wire_source(None).unwrap()).unwrap();
        assert_eq!(data.matches("selection_groups").count(), 1);
        assert!(data.contains("panel-left"));
    }
}

#[cfg(test)]
mod picker_tests {
    use super::*;
    fn invoice() -> Attrs {
        attrs([
            ("storepath", ".rows".into()),
            ("rowMode", "values".into()),
            ("picker", "product_id".into()),
            ("picker_storepath", ".products".into()),
            ("picker_identifier", "id".into()),
            ("picker_columns", "id,description".into()),
            (
                "picker_filter",
                Value::Object(attrs([("value", "^active$".into())])),
            ),
        ])
    }

    #[test]
    fn invoice_routes_configurator_options_to_the_grid() {
        let mut builder = GramlotBuilder::new();
        let mut args = invoice();
        args.insert("configuratorPalette".into(), true.into());
        args.insert("viewStore".into(), "views".into());
        args.insert("onDroppedColumn".into(), "invoice.column".into());
        let frame = builder.frame_grid(None, args).unwrap();
        let grid = builder.frame_grid_node(&frame).unwrap();
        let data = write_source(&builder.wire_source(None).unwrap()).unwrap();
        assert!(data.contains("grid:configuratorPalette") && data.contains("grid:picker"));
        let node = builder.source.get_node(&grid.path.join(".")).unwrap();
        assert_eq!(node.attrs["viewStore"], Value::from("views"));
        assert_eq!(node.attrs["onDroppedColumn"], Value::from("invoice.column"));
    }

    #[test]
    fn picker_routes_structured_parameters_and_drop() {
        let mut builder = GramlotBuilder::new();
        builder.frame_grid(None, invoice()).unwrap();
        let data = write_source(&builder.wire_source(None).unwrap()).unwrap();
        for marker in [
            "grid:picker",
            "gridPicker.drop",
            "product_id",
            ".products",
            "^active$",
        ] {
            assert!(data.contains(marker), "{marker}");
        }
        assert!(!data.contains("picker_filter"));
    }

    #[test]
    fn picker_rejects_incomplete_options_and_conflicting_drop() {
        for key in [
            "picker",
            "picker_columns",
            "picker_identifier",
            "picker_storepath",
        ] {
            let mut args = invoice();
            args.shift_remove(key);
            assert!(GramlotBuilder::new().frame_grid(None, args).is_err());
        }
        for key in ["picker_nodup", "picker_unknown", "grid_onDrop"] {
            let mut args = invoice();
            args.insert(key.into(), "invalid".into());
            assert!(GramlotBuilder::new().frame_grid(None, args).is_err());
        }
    }
}
