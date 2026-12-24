use super::*;
use crate::asqueel_relations::{fieldcell, measure_path};
use regex::Regex;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn dtype(t: &str) -> &str {
    match t {
        "A" | "C" => "T",
        "I" => "L",
        _ => t,
    }
}

// Existing saved views use the Python adapter's quoted tuple as the alias seed.
fn quoted(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = q.to_string();
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ if c == q || c == '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push(q);
    out
}

#[derive(Clone)]
struct Cell {
    field: String,
    name: String,
    kind: String,
    getter: String,
    visible: bool,
}
#[derive(Clone, Default)]
pub(super) struct Projection {
    cells: Vec<Cell>,
    paths: BTreeMap<String, String>,
    extra: BTreeMap<String, String>,
    params: BTreeMap<String, String>,
}
impl Projection {
    pub fn new(spec: &VirtualSelectionStore, source: &Bag) -> Self {
        let mut p = Self::default();
        let re = Regex::new(r"(?i)^\$?((?:@\w+\.)*\w+)(?:\s+AS\s+(\w+))?$").unwrap();
        for part in spec.columns.split(',') {
            if let Some(m) = re.captures(part.trim()) {
                let alias = m.get(2).unwrap_or(m.get(1).unwrap()).as_str();
                p.paths.insert(m[1].into(), alias.into());
            }
        }
        for &field in spec.fields {
            let info = p
                .paths
                .iter()
                .find(|(_, a)| a.as_str() == field)
                .and_then(|(path, _)| fieldcell(source, spec.table, path).ok())
                .unwrap_or_default();
            p.cells.push(Cell {
                visible: true,
                field: field.into(),
                name: info["name"].as_str().unwrap_or(field).into(),
                kind: dtype(info["dtype"].as_str().unwrap_or("T")).into(),
                getter: field.into(),
            });
        }
        p
    }
    pub fn numeric_fields(&self) -> Vec<String> {
        self.cells
            .iter()
            .filter(|c| matches!(c.kind.as_str(), "I" | "L" | "N" | "R" | "F"))
            .map(|c| c.field.clone())
            .collect()
    }
    pub fn fields(&self, spec: &VirtualSelectionStore) -> Vec<String> {
        spec.fields
            .iter()
            .map(|s| s.to_string())
            .chain(self.extra.keys().cloned())
            .collect()
    }
    pub fn getter<'a>(&'a self, field: &'a str) -> &'a str {
        self.cells
            .iter()
            .find(|c| c.field == field)
            .map_or(field, |c| c.getter.as_str())
    }
    pub fn query(&self, spec: &VirtualSelectionStore) -> (String, Json) {
        let mut columns = spec.columns.to_owned();
        for expr in self.extra.values() {
            columns.push_str(", ");
            columns.push_str(expr);
        }
        (columns, json!(self.params))
    }
    fn add(
        &mut self,
        spec: &VirtualSelectionStore,
        path: &str,
        key: &str,
    ) -> Result<String, String> {
        if let Some(existing) = self.paths.get(path) {
            return Ok(existing.clone());
        }
        if spec.fields.contains(&key) || self.extra.contains_key(key) {
            return Err("Duplicate column alias".into());
        }
        let prefix = if path.starts_with('@') { "" } else { "$" };
        self.extra
            .insert(key.into(), format!("{prefix}{path} AS {key}"));
        self.paths.insert(path.into(), key.into());
        Ok(key.into())
    }
    fn measure(
        &mut self,
        spec: &VirtualSelectionStore,
        source: &Bag,
        field: &str,
        operations: &str,
        sep: &str,
    ) -> Result<Cell, String> {
        let (scopes, mut expr, mut kind) = measure_path(source, spec.table, field)?;
        let ops: Vec<_> = operations.split(',').collect();
        if ops.len() != scopes.len() {
            return Err("Choose an aggregate for each to-many relation".into());
        }
        if sep.chars().count() > 64 || sep.contains('\0') {
            return Err("Invalid separator".into());
        }
        let join = ops.last() == Some(&"join");
        let seed = format!(
            "('{}', '{}', {})",
            field,
            operations,
            quoted(if join { sep } else { "" })
        );
        let alias = format!(
            "agg_{}",
            &format!("{:x}", Sha256::digest(seed.as_bytes()))[..20]
        );
        if spec.fields.contains(&alias.as_str()) {
            return Err("Duplicate column alias".into());
        }
        let mut name = expr.replace(['$', '@'], "");
        for (i, (scope, op)) in scopes.iter().zip(ops.iter().copied()).enumerate() {
            let label = format!("{}.{name}", scope.replace('@', ""));
            name = if op == "distinct" {
                format!("count(distinct {label})")
            } else {
                format!("{op}({label})")
            };
            let numeric = matches!(kind.as_str(), "N" | "I" | "L" | "R");
            let string = matches!(kind.as_str(), "A" | "C" | "T");
            kind = match op {
                "join" if string && i + 1 == ops.len() => {
                    self.params.insert(format!("{alias}_sep"), sep.into());
                    expr = format!("{scope}.aggregate(join({expr}, :{alias}_sep) AS {alias})");
                    kind = "T".into();
                    continue;
                }
                "sum" | "avg" if numeric => "N",
                "count" | "distinct" => "L",
                "min" | "max"
                    if numeric || string || matches!(kind.as_str(), "D" | "H" | "DHZ") =>
                {
                    dtype(&kind)
                }
                _ => return Err("Invalid aggregate for this field type".into()),
            }
            .to_string();
            expr = if op == "distinct" {
                format!("{scope}.count(DISTINCT {expr})")
            } else {
                format!("{scope}.{op}({expr})")
            };
        }
        if !join {
            expr.push_str(&format!(" AS {alias}"));
        }
        self.extra.insert(alias.clone(), expr);
        Ok(Cell {
            visible: true,
            field: alias.clone(),
            name,
            kind,
            getter: alias,
        })
    }
    pub fn change(
        &mut self,
        spec: &VirtualSelectionStore,
        source: &Bag,
        req: &Bag,
    ) -> Result<bool, String> {
        let count = self.extra.len();
        let field = text(req, "field")?;
        let place = text(req, "placement")?;
        if !matches!(place.as_str(), "toggle" | "remove" | "before" | "after") {
            return Err("Invalid column drop".into());
        }
        let target = text(req, "target").ok();
        if target
            .as_ref()
            .is_some_and(|t| !self.cells.iter().any(|c| c.visible && c.field == *t))
        {
            return Err("The destination column is no longer visible.".into());
        }
        if place == "remove" {
            if let Some(cell) = self.cells.iter_mut().find(|c| c.field == field) {
                cell.visible = false;
            }
            return Ok(false);
        }
        let path = crate::asqueel_relations::column_path(source, spec.table, &field)?;
        let relation = path != field;
        let field = path;
        if !Regex::new(r"^(?:@[A-Za-z_][A-Za-z_0-9]*\.)*[A-Za-z_][A-Za-z_0-9]*$")
            .unwrap()
            .is_match(&field)
        {
            return Err("Invalid field path".into());
        }
        let mut cell = if req.get_item_static("operations").is_some() {
            self.measure(
                spec,
                source,
                &field,
                &text(req, "operations")?,
                &text(req, "separator").unwrap_or_else(|_| ", ".into()),
            )?
        } else if let Some(current) = self.cells.iter().find(|c| !relation && c.field == field) {
            current.clone()
        } else {
            let info = fieldcell(source, spec.table, &field)?;
            let key = self.add(spec, &field, info["field"].as_str().ok_or("Invalid field")?)?;
            let getter = if let Some(path) = info["caption_field"].as_str() {
                self.add(
                    spec,
                    path,
                    info["field_getter"].as_str().ok_or("Missing getter")?,
                )?
            } else {
                key.clone()
            };
            Cell {
                visible: true,
                field: key,
                getter,
                kind: dtype(info["dtype"].as_str().ok_or("Invalid type")?).into(),
                name: info["name"].as_str().unwrap_or(&field).into(),
            }
        };
        if target.as_ref() == Some(&cell.field) {
            return Ok(false);
        }
        if let Some(pos) = self.cells.iter().position(|c| c.field == cell.field) {
            if place == "toggle" {
                self.cells[pos].visible = !self.cells[pos].visible;
                return Ok(false);
            }
            self.cells.remove(pos);
        }
        let index = target
            .and_then(|t| self.cells.iter().position(|c| c.field == t))
            .map_or(self.cells.len(), |i| i + usize::from(place == "after"));
        cell.visible = true;
        self.cells.insert(index, cell);
        Ok(count != self.extra.len())
    }
    pub fn structure(&self) -> Bag {
        let mut cells = Bag::new();
        for cell in self.cells.iter().filter(|c| c.visible) {
            let mut node = BagNode::new(cell.field.clone(), Value::default());
            for (k, v) in [
                ("tag", "cell"),
                ("field", &cell.field),
                ("name", &cell.name),
                ("dtype", &cell.kind),
                ("width", "145px"),
            ] {
                node.attrs.insert(k.into(), v.to_owned().into());
            }
            if cell.getter != cell.field {
                node.attrs
                    .insert("field_getter".into(), cell.getter.clone().into());
            }
            cells.append_node(node);
        }
        let mut data = Bag::new();
        data.set_item("view_0.rows_0", cells).unwrap();
        data.set_item("info.columnsets", Bag::new()).unwrap();
        data
    }
}
