//! Browse physical columns and qualified foreign keys from an Asqueel SqlSourceBag.
//! The invoice model contains no virtual columns, composites or column groups.
use crate::tree_store::branch;
use genro_bag::{Attrs, Bag, BagNode, Value};
use serde_json::{json, Value as Json};
use std::collections::HashSet;

fn children(node: &BagNode) -> &[BagNode] {
    node.value.as_bag().map_or(&[], Bag::nodes)
}

fn members<'a>(node: &'a BagNode, collection: &str) -> &'a [BagNode] {
    node.value
        .as_bag()
        .and_then(|bag| bag.get_node(collection))
        .map_or(&[], children)
}

fn text<'a>(node: &'a BagNode, key: &str) -> Option<&'a str> {
    match node.attrs.get(key) {
        Some(Value::Scalar(genro_bag::genro_tytx::Value::Str(value))) => Some(value),
        _ => None,
    }
}

fn caption(node: &BagNode) -> &str {
    text(node, "name_long")
        .or_else(|| text(node, "name_short"))
        .unwrap_or(&node.label)
}

struct Edge<'a> {
    label: String,
    destination: String,
    mode: &'static str,
    column: &'a BagNode,
    joiner: Json,
}

fn edges<'a>(source: &'a Bag, table: &str) -> Result<Vec<Edge<'a>>, String> {
    let packages = source
        .get_node("db.packages")
        .ok_or("Missing model packages")?;
    let mut result = Vec::new();
    for pkg in children(packages) {
        for owner in members(pkg, "tables") {
            let origin = format!("{}.{}", pkg.label, owner.label);
            for column in members(owner, "columns") {
                for declaration in children(column)
                    .iter()
                    .filter(|n| n.node_tag.as_deref() == Some("relation"))
                {
                    let one =
                        text(declaration, "related_column").ok_or("Missing relation target")?;
                    let (target, _) = one.rsplit_once('.').ok_or("Invalid relation target")?;
                    let many = format!("{origin}.{}", column.label);
                    let inverse = text(declaration, "relation_name")
                        .map(str::to_owned)
                        .unwrap_or_else(|| many.replace('.', "_"));
                    let mut joiner = json!({"one_relation":one,"many_relation":many,
                        "private_relation":text(declaration,"relation_name").is_none(),
                        "case_insensitive":declaration.attrs.get("insensitive")==Some(&true.into())});
                    // The source owns referential actions; NO ACTION is absent in Kajenn's inspector.
                    for key in ["onUpdate_sql", "onDelete_sql", "onUpdate", "onDelete"] {
                        if let Some(value) = text(declaration, key) {
                            let value = value.to_ascii_lowercase().replace(' ', "");
                            if value != "noaction" {
                                joiner[key] = json!(value);
                            }
                        }
                    }
                    if origin == table {
                        let mut attrs = joiner.clone();
                        attrs["mode"] = json!("O");
                        attrs["foreignkey"] =
                            json!(declaration.attrs.get("foreign_key") == Some(&true.into()));
                        attrs["relation_name"] = json!(inverse);
                        attrs["resolver_kwargs"] = json!({});
                        result.push(Edge {
                            label: format!(
                                "@{}",
                                text(declaration, "name").unwrap_or(&column.label)
                            ),
                            destination: target.into(),
                            mode: "O",
                            column,
                            joiner: attrs,
                        });
                    }
                    if target == table {
                        let mut attrs = joiner;
                        attrs["mode"] = json!("M");
                        result.push(Edge {
                            label: format!("@{inverse}"),
                            destination: origin.clone(),
                            mode: "M",
                            column,
                            joiner: attrs,
                        });
                    }
                }
            }
        }
    }
    Ok(result)
}

fn table_node<'a>(source: &'a Bag, name: &str) -> Result<&'a BagNode, String> {
    let (package, name) = name
        .split_once('.')
        .ok_or("Expected a qualified table name")?;
    source
        .get_node(&format!("db.packages.{package}.tables.{name}"))
        .ok_or_else(|| "Unknown model table".into())
}

fn column_attrs(column: &BagNode) -> Attrs {
    let mut attrs = column.attrs.clone();
    attrs.shift_remove("_meta");
    for flag in ["unique", "indexed", "readOnly", "unmodifiable"] {
        attrs.entry(flag.to_owned()).or_insert(false.into());
    }
    attrs
}

struct Level<'a> {
    source: &'a Bag,
    root_caption: &'a str,
    path: &'a str,
    captions: Vec<&'a str>,
    visited: HashSet<String>,
    many: Vec<String>,
}

impl Level<'_> {
    fn item(
        &self,
        label: &str,
        caption: &str,
        dtype: &str,
        value: Value,
        mut attrs: Attrs,
    ) -> BagNode {
        if !self.many.is_empty() {
            attrs.insert("many_path".into(), self.many.join(".").into());
        }
        attrs.insert("caption".into(), caption.into());
        attrs.insert(
            "fullcaption".into(),
            self.captions
                .iter()
                .copied()
                .chain([caption])
                .collect::<Vec<_>>()
                .join(".")
                .into(),
        );
        attrs.insert(
            "fieldpath".into(),
            if self.path.is_empty() {
                label.to_owned()
            } else {
                format!("{}.{label}", self.path)
            }
            .into(),
        );
        attrs.insert("root_table_caption".into(), self.root_caption.into());
        attrs.insert("dtype".into(), dtype.into());
        attrs.insert("badge".into(), dtype.into());
        let mut node = BagNode::new(label, value);
        node.attrs = attrs;
        node
    }

    fn relation(&self, edge: &Edge) -> Result<BagNode, String> {
        let forward = edge.mode == "O";
        let mut attrs = if forward {
            column_attrs(edge.column)
        } else {
            Attrs::new()
        };
        attrs.insert("joiner".into(), edge.joiner.clone().into());
        attrs.insert("node_kind".into(), "relation".into());
        attrs.insert(
            "relation_direction".into(),
            (if forward { "ascending" } else { "descending" }).into(),
        );
        attrs.insert(
            "badge_color".into(),
            (if forward { "#218544" } else { "#246ed4" }).into(),
        );
        if self.visited.contains(&edge.destination) {
            attrs.insert("loop".into(), true.into());
        }
        Ok(self.item(
            &edge.label,
            caption(table_node(self.source, &edge.destination)?),
            if forward { "RO" } else { "RM" },
            branch(),
            attrs,
        ))
    }
}

/// Only roots declared by the page and actual relation steps may be explored.
pub fn relation_level(source: &Bag, roots: &[&str], request: &Json) -> Result<Bag, String> {
    let root = request["table"].as_str().ok_or("Expected a table")?;
    if !roots.contains(&root) {
        return Err("Relation root is not exposed".into());
    }
    let path = request
        .get("path")
        .map(|v| v.as_str().ok_or("Expected a relation path"))
        .transpose()?
        .unwrap_or("");
    let mut level = Level {
        source,
        path,
        root_caption: caption(table_node(source, root)?),
        captions: Vec::new(),
        many: vec![],
        visited: HashSet::from([root.to_owned()]),
    };
    let mut current = root.to_owned();
    let mut tables = Vec::new();
    if !path.is_empty() {
        for step in path.split('.') {
            let edge = edges(source, &current)?
                .into_iter()
                .find(|e| e.label == step)
                .ok_or("Unknown relation path")?;
            if edge.mode == "M" {
                level.many.push(step[1..].into());
            }
            current = edge.destination;
            tables.push(current.replace('.', "_"));
            level.visited.insert(current.clone());
            level.captions.push(caption(table_node(source, &current)?));
        }
    }
    let table = table_node(source, &current)?;
    let (package, name) = current.split_once('.').unwrap();
    let namespace = format!("{package}_");
    let prefix = tables
        .iter()
        .map(|name| name.strip_prefix(&namespace).unwrap_or(name))
        .collect::<Vec<_>>()
        .join("_");
    let relations = edges(source, &current)?;
    let mut bag = Bag::new();
    for column in members(table, "columns") {
        let mut attrs = column_attrs(column);
        if !prefix.is_empty() {
            attrs.insert("prfx".into(), prefix.as_str().into());
        }
        attrs.insert("table".into(), name.into());
        attrs.insert("pkg".into(), package.into());
        attrs.insert("node_kind".into(), "column".into());
        if level.many.is_empty() {
            let mut cell = Attrs::new();
            cell.insert("name".into(), caption(column).into());
            cell.insert(
                "dtype".into(),
                text(column, "dtype").ok_or("Missing field type")?.into(),
            );
            for key in ["format", "width"] {
                if let Some(value) = text(column, key) {
                    cell.insert(key.into(), value.into());
                }
            }
            attrs.insert("fieldcellattr".into(), Value::Object(cell));
        }
        bag.append_node(level.item(
            &column.label,
            caption(column),
            text(column, "dtype").ok_or("Missing field type")?,
            Value::default(),
            attrs,
        ));
        for edge in relations
            .iter()
            .filter(|e| e.mode == "O" && e.column.label == column.label)
        {
            bag.append_node(level.relation(edge)?);
        }
    }
    for edge in relations.iter().filter(|e| e.mode == "M") {
        bag.append_node(level.relation(edge)?);
    }
    Ok(bag)
}

/// Resolve a server-declared to-one path. The row retains the foreign key.
pub fn fieldcell(source: &Bag, table: &str, field: &str) -> Result<Json, String> {
    let mut parts: Vec<_> = field.split('.').collect();
    let leaf = parts.pop().ok_or("Missing field")?;
    let mut owner = table.to_owned();
    for step in &parts {
        let links = edges(source, &owner)?;
        let link = links
            .iter()
            .find(|e| e.mode == "O" && e.label == *step)
            .ok_or("Unknown to-one relation")?;
        owner = link.destination.clone();
    }
    let column = members(table_node(source, &owner)?, "columns")
        .iter()
        .find(|c| c.label == leaf)
        .ok_or("Unknown column")?;
    let alias = field.replace(['@', '.'], "_");
    let key = if parts.is_empty() {
        format!("${leaf}")
    } else {
        format!("{field} AS {alias}")
    };
    let mut result = json!({"field":alias,"field_getter":alias,"name":caption(column),
        "dtype":text(column,"dtype"),"sqlcolumn":key});
    let links = edges(source, &owner)?;
    let mut direct = links
        .iter()
        .filter(|e| e.mode == "O" && e.column.label == leaf);
    let Some(link) = direct.next() else {
        return Ok(result);
    };
    if direct.next().is_some() {
        return Err("Ambiguous relation".into());
    }
    let target = table_node(source, &link.destination)?;
    result["related_table"] = json!(link.destination);
    let Some(label) = text(column, "caption_field").or_else(|| text(target, "caption_field"))
    else {
        return Ok(result);
    };
    if !members(target, "columns").iter().any(|c| c.label == label) {
        return Err("Unknown caption column".into());
    }
    parts.push(link.label.as_str());
    parts.push(label);
    let path = parts.join(".");
    let getter = path.replace(['@', '.'], "_");
    result["sqlcolumn"] = json!(format!("{key},{path} AS {getter}"));
    result["field_getter"] = json!(getter);
    result["caption_field"] = json!(path);
    Ok(result)
}

#[cfg(all(test, feature = "asqueel"))]
mod fieldcell_tests {
    use super::*;
    use crate::kw;
    use asqueel::prelude::*;
    #[test]
    fn relation_keeps_key_and_caption() {
        let mut model = ModelBuilder::new();
        let mut db = model.db("test", kw! {implementation:"postgres"}).unwrap();
        let mut pkg = db
            .package("billing", kw! {sqlschema:"billing",sqlprefix:false})
            .unwrap();
        let mut customer = pkg
            .table("customer", kw! {pkey:"id",caption_field:"name"})
            .unwrap();
        customer.column("id", kw! {dtype:"I"}).unwrap();
        customer.column("name", kw! {dtype:"T"}).unwrap();
        let mut invoice = pkg.table("invoice", kw! {pkey:"id"}).unwrap();
        invoice.column("id", kw! {dtype:"I"}).unwrap();
        invoice
            .column("customer_id", kw! {dtype:"I"})
            .unwrap()
            .relation("billing.customer.id", kw! {})
            .unwrap();
        let source = model.finish().unwrap();
        let spec = fieldcell(&source, "billing.invoice", "customer_id").unwrap();
        assert_eq!(spec["field"], "customer_id");
        assert_eq!(spec["field_getter"], "_customer_id_name");
        assert_eq!(
            spec["sqlcolumn"],
            "$customer_id,@customer_id.name AS _customer_id_name"
        );
        assert!(fieldcell(&source, "billing.invoice", "@missing.id").is_err());
    }
}

#[cfg(feature = "asqueel")]
pub(crate) fn measure_path(
    source: &Bag,
    table: &str,
    field: &str,
) -> Result<(Vec<String>, String, String), String> {
    let mut parts: Vec<_> = field.split('.').collect();
    let leaf = parts.pop().ok_or("Missing field")?;
    let mut owner = table.to_owned();
    let mut scopes = Vec::new();
    let mut path = Vec::new();
    for step in parts {
        let links = edges(source, &owner)?;
        let mut matches = links.iter().filter(|e| e.label == step);
        let link = matches.next().ok_or("Unknown relation")?;
        if matches.next().is_some() {
            return Err("Ambiguous relation".into());
        }
        path.push(step);
        if link.mode == "M" {
            scopes.push(path.join("."));
            path.clear();
        }
        owner = link.destination.clone();
    }
    let column = members(table_node(source, &owner)?, "columns")
        .iter()
        .find(|c| c.label == leaf)
        .ok_or("Unknown column")?;
    let expression = if path.is_empty() {
        format!("${leaf}")
    } else {
        path.push(leaf);
        path.join(".")
    };
    scopes.reverse();
    Ok((
        scopes,
        expression,
        text(column, "dtype")
            .ok_or("Missing field type")?
            .to_owned(),
    ))
}

#[cfg(feature = "asqueel")]
pub(crate) fn column_path(source: &Bag, table: &str, path: &str) -> Result<String, String> {
    let mut parts: Vec<_> = path.split('.').collect();
    let last = parts.pop().ok_or("Missing field")?;
    if !last.starts_with('@') {
        return Ok(path.to_owned());
    }
    let mut owner = table.to_string();
    for step in &parts {
        owner = edges(source, &owner)?
            .into_iter()
            .find(|e| e.label == *step)
            .ok_or("Unknown relation")?
            .destination;
    }
    let links = edges(source, &owner)?;
    let mut candidates = links.iter().filter(|e| e.mode == "O" && e.label == last);
    let link = candidates.next().ok_or("Expected a to-one relation")?;
    if candidates.next().is_some() {
        return Err("Ambiguous relation".into());
    }
    parts.push(link.column.label.as_str());
    Ok(parts.join("."))
}
