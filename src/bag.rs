//! Ordered Data Bags and the TYTX JSON values accepted by Gramlot's data endpoints.
use serde_json::{json, Map, Value};

use genro_bag::genro_tytx::{self as tytx, Registry, Transport};
use genro_bag::{Bag as NativeBag, BagClass, Value as NativeValue};
use std::sync::LazyLock;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut registry = Registry::default();
    genro_bag::register_bag(&mut registry).expect("fresh Bag registry");
    for name in ["SourceBag", "GramlotBuilderBag"] {
        tytx::register_subtype(
            &mut registry,
            "X",
            BagClass::subclass(name, "X").cls(),
            None,
        )
        .expect("distinct Source classes");
    }
    registry
});

/// The TYTX registry of the server: Bag and the Source classes.
pub(crate) fn registry() -> &'static Registry {
    &REGISTRY
}

pub fn read_bag(text: &str) -> Result<NativeBag, String> {
    NativeBag::from_tytx(&REGISTRY, &text.into(), Transport::Json, true)
}

fn bag_text(bag: &NativeBag) -> Result<String, String> {
    Ok(bag.to_tytx(&REGISTRY, Transport::Json)?.cast_str())
}

/// One parsed field of the Gramlot JSON envelope (no outer ::JS suffix).
pub fn encode_field(value: &NativeValue) -> Result<Value, String> {
    Ok(match value {
        NativeValue::Bag(bag) => Value::String(bag_text(bag)?),
        NativeValue::Resolver(resolver) => Value::String(resolver.to_wire_string()?),
        NativeValue::List(items) => {
            Value::Array(items.iter().map(encode_field).collect::<Result<_, _>>()?)
        }
        NativeValue::Object(items) => Value::Object(
            items
                .iter()
                .map(|(key, value)| Ok::<_, String>((key.clone(), encode_field(value)?)))
                .collect::<Result<_, _>>()?,
        ),
        NativeValue::Scalar(tytx::Value::Str(text)) => Value::String(wire_text(text)),
        NativeValue::Scalar(scalar) => {
            let encoded = tytx::to_tytx_iter(&REGISTRY, [scalar.clone()])
                .next()
                .unwrap()
                .and_then(|value| tytx::json_dumps(&value))
                .map_err(|e| e.to_string())?;
            serde_json::from_slice(&encoded).map_err(|e| e.to_string())?
        }
    })
}

pub(crate) fn decode_field(value: &Value) -> Result<NativeValue, String> {
    let item = NativeValue::from(value.clone()).tytx_value(&REGISTRY)?;
    tytx::from_tytx_iter(&REGISTRY, [item])
        .next()
        .unwrap()
        .map(NativeValue::from)
        .map_err(|e| e.to_string())
}

#[derive(Clone, Debug)]
pub enum DataValue {
    Json(Value),
    Bag(Bag),
    EncodedBag(EncodedBag),
    /// Server-only. Use DataValue::localizer for a data endpoint result.
    Template {
        marked: String,
        params: Value,
    },
}

/// Native Bags are encoded by genro-bag, including typed attributes and class markers.
#[derive(Clone, Debug)]
pub struct EncodedBag(String);

impl TryFrom<genro_bag::Bag> for DataValue {
    type Error = String;
    fn try_from(bag: genro_bag::Bag) -> Result<Self, Self::Error> {
        Ok(Self::EncodedBag(EncodedBag(bag_text(&bag)?)))
    }
}

impl From<Value> for DataValue {
    fn from(value: Value) -> Self {
        Self::Json(value)
    }
}

impl From<Bag> for DataValue {
    fn from(value: Bag) -> Self {
        Self::Bag(value)
    }
}

pub(crate) fn wire_text(text: &str) -> String {
    if text.contains("::") {
        format!("{text}::T")
    } else {
        text.to_owned()
    }
}

pub(crate) fn wire_json(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(wire_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(wire_json).collect()),
        Value::Object(items) => Value::Object(
            items
                .iter()
                .map(|(k, v)| (k.clone(), wire_json(v)))
                .collect(),
        ),
        scalar => scalar.clone(),
    }
}

impl DataValue {
    /// Compose a marked template once, in the language of the authorized request.
    pub fn localizer(marked: impl Into<String>, params: Value) -> Self {
        Self::Template {
            marked: marked.into(),
            params,
        }
    }

    pub(crate) fn project(
        &self,
        request: Option<crate::localization::Request<'_>>,
    ) -> Result<NativeValue, String> {
        match self {
            Self::Template { marked, params } => {
                let text = request
                    .ok_or("RPC template requires a localizer")?
                    .render(marked, params)?;
                Ok(NativeValue::from(Value::String(text)))
            }
            Self::Bag(bag) => {
                let mut nodes = Vec::with_capacity(bag.0.len());
                for node in &bag.0 {
                    let mut out =
                        genro_bag::BagNode::new(node.label.clone(), node.value.project(request)?);
                    for (key, value) in &node.attrs {
                        let mut attr = NativeValue::from(value.clone());
                        crate::source::localize_data(&mut attr, request.map(|r| r.table));
                        out.attrs.insert(key.clone(), attr);
                    }
                    nodes.push(out);
                }
                Ok(NativeValue::Bag(NativeBag::from_nodes(nodes)))
            }
            Self::Json(_) | Self::EncodedBag(_) => {
                let mut value = self.to_native()?;
                crate::source::localize_data(&mut value, request.map(|r| r.table));
                Ok(value)
            }
        }
    }

    /// The native value of an endpoint result: a Bag goes as a Bag block of the answer, a JSON value
    /// as the `value` of the envelope.
    pub fn to_native(&self) -> Result<NativeValue, String> {
        Ok(match self {
            Self::Template { .. } => return Err("RPC template requires request projection".into()),
            Self::EncodedBag(bag) => NativeValue::Bag(read_bag(&bag.0)?),
            Self::Bag(bag) => NativeValue::Bag(read_bag(&bag.to_tytx())?),
            Self::Json(value) => NativeValue::from(value.clone()),
        })
    }
}

/// Labels are literal. Nest a Bag to create a branch, including an empty branch.
#[derive(Clone, Debug, Default)]
pub struct Bag(Vec<BagNode>);

#[derive(Clone, Debug)]
pub struct BagNode {
    label: String,
    value: DataValue,
    attrs: Map<String, Value>,
}

impl BagNode {
    pub fn new(label: impl Into<String>, value: impl Into<DataValue>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            attrs: Map::new(),
        }
    }

    pub fn attr(mut self, name: &str, value: impl Into<Value>) -> Self {
        assert_ne!(name, "__cls", "__cls is reserved for Bag subclasses");
        self.attrs.insert(name.to_owned(), value.into());
        self
    }
}

impl<const N: usize> From<[BagNode; N]> for Bag {
    fn from(nodes: [BagNode; N]) -> Self {
        Self(nodes.into())
    }
}

impl FromIterator<BagNode> for Bag {
    fn from_iter<T: IntoIterator<Item = BagNode>>(nodes: T) -> Self {
        Self(nodes.into_iter().collect())
    }
}

impl Bag {
    pub fn to_tytx(&self) -> String {
        let mut rows = Vec::new();
        let mut typed = false;
        self.write_rows(&mut Vec::new(), &mut rows, &mut typed);
        format!(
            "{}{}::X",
            json!({"rows":rows}),
            if typed { "::JS" } else { "" }
        )
    }

    fn write_rows(&self, path: &mut Vec<String>, rows: &mut Vec<Value>, typed: &mut bool) {
        for node in &self.0 {
            let label = wire_text(&node.label);
            let mut attrs: Map<_, _> = node
                .attrs
                .iter()
                .map(|(k, v)| (k.clone(), wire_json(v)))
                .collect();
            let value = match &node.value {
                DataValue::EncodedBag(bag) => {
                    // A nested Bag uses a branch marker and paths relative to the outer root.
                    let (payload, class) = bag.0.rsplit_once("::").expect("native TYTX Bag");
                    let json = payload.strip_suffix("::JS");
                    *typed |= json.is_some();
                    let mut child: Value =
                        serde_json::from_str(json.unwrap_or(payload)).expect("native Bag payload");
                    if let Some(marker) = child.get_mut("__cls") {
                        attrs.insert("__cls".into(), marker.take());
                    }
                    rows.push(json!([path, label, null, format!("::{class}"), attrs]));
                    for mut row in child["rows"]
                        .as_array_mut()
                        .expect("native Bag rows")
                        .drain(..)
                    {
                        let relative = row[0].as_array_mut().expect("expanded native Bag path");
                        relative.splice(0..0, path.iter().chain([&label]).map(|s| json!(s)));
                        rows.push(row);
                    }
                    continue;
                }
                DataValue::Template { .. } => panic!("RPC template requires request projection"),
                DataValue::Bag(_) => json!("::X"),
                DataValue::Json(Value::Null) => json!("::NN"),
                DataValue::Json(value) => wire_json(value),
            };
            rows.push(json!([path, label, null, value, attrs]));
            if let DataValue::Bag(branch) = &node.value {
                path.push(label);
                branch.write_rows(path, rows, typed);
                path.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_bag_keeps_typed_attributes_when_nested_in_an_endpoint_bag() {
        let mut record = genro_bag::BagNode::new("record", genro_bag::Value::default());
        let price = NativeValue::from(tytx::Value::Decimal("12.30".parse().unwrap()));
        record.attrs.insert("price".into(), price.clone());
        let child = DataValue::try_from(genro_bag::Bag::from_nodes(vec![record])).unwrap();
        let parent = Bag::from([BagNode::new("selection", child)]);
        let restored = read_bag(&parent.to_tytx()).unwrap();
        assert_eq!(
            restored.get_node("selection.record").unwrap().attrs["price"],
            price
        );
    }

    #[test]
    fn ordered_bag_rows_preserve_literal_labels_attributes_and_nulls() {
        let children = Bag::from([
            BagNode::new("number", json!(34)).attr("note", "end::L"),
            BagNode::new("blank", Value::Null),
            BagNode::new("empty", Bag::default()),
        ]);
        let bag = Bag::from([
            BagNode::new("literal.path::L", children),
            BagNode::new("enabled", json!(true)),
            BagNode::new("code", json!("34::L")),
        ]);
        let wire = bag.to_tytx();
        let payload: Value = serde_json::from_str(wire.strip_suffix("::X").unwrap()).unwrap();
        assert_eq!(
            payload["rows"],
            json!([
                [[],"literal.path::L::T",null,"::X",{}],
                [["literal.path::L::T"],"number",null,34,{"note":"end::L::T"}],
                [["literal.path::L::T"],"blank",null,"::NN",{}],
                [["literal.path::L::T"],"empty",null,"::X",{}],
                [[],"enabled",null,true,{}],
                [[],"code",null,"34::L::T",{}]
            ])
        );
    }
}
