use super::*;
use serde_json::{json, Value as Json};
use std::collections::{HashMap, HashSet};

type Terms = Vec<(String, Option<String>)>;
#[derive(Clone)]
pub(super) struct Report {
    pub revision: i64,
    pub tree: bool,
    pub counter: bool,
    pub plan: String,
    pub selected: Vec<String>,
    pub branch_total: Option<i64>,
    levels: Vec<Vec<(String, String)>>,
    measures: Vec<(String, String, bool)>,
    having: Vec<String>,
    params: Json,
    keys: HashMap<String, Terms>,
    paths: HashMap<String, (String, usize)>,
    loaded: HashSet<String>,
    pub(super) rows: Bag,
    meta: Bag,
    flat: Vec<Attrs>,
    start: usize,
}
fn put(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn column(cells: &mut Bag, field: &str, name: &str, dtype: &str, width: &str) {
    let mut node = BagNode::new(field.to_owned(), Value::default());
    for (k, v) in [
        ("tag", "cell"),
        ("field", field),
        ("name", name),
        ("dtype", dtype),
        ("width", width),
    ] {
        node.attrs.insert(k.into(), v.to_owned().into());
    }
    if field == "path" {
        node.attrs.insert("hierarchical".into(), "/".into());
    }
    cells.append_node(node);
}
pub(super) fn initial_structure() -> Bag {
    let mut cells = Bag::new();
    column(&mut cells, "dimension", "Group", "T", "70%");
    column(&mut cells, "nrows", "Count", "L", "30%");
    let mut structure = Bag::new();
    structure.set_item("view_0.rows_0", cells).unwrap();
    structure.set_item("info.columnsets", Bag::new()).unwrap();
    structure
}

impl Report {
    pub fn new(
        fields: &[&str],
        plan: String,
        tree: bool,
        counter: bool,
        revision: i64,
    ) -> Result<Self, String> {
        if plan.len() > 32768 {
            return Err("Invalid grouping plan".into());
        }
        let items: Vec<Json> = serde_json::from_str(&plan).map_err(put)?;
        if !(1..=16).contains(&items.len()) {
            return Err("Expected one to sixteen fields".into());
        }
        let mut r = Self {
            tree,
            counter,
            revision,
            plan,
            levels: vec![],
            measures: vec![],
            having: vec![],
            params: json!({}),
            keys: HashMap::new(),
            paths: HashMap::new(),
            loaded: HashSet::new(),
            rows: Bag::new(),
            meta: Bag::new(),
            flat: vec![],
            start: 0,
            selected: vec![],
            branch_total: None,
        };
        let mut seen = HashSet::new();
        for (i, item) in items.iter().enumerate() {
            let field = item["field"].as_str().ok_or("Missing field")?;
            let caption = item["caption"].as_str().ok_or("Missing caption")?;
            if !fields.contains(&field)
                || !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || caption.trim().is_empty()
                || caption.len() > 320
            {
                return Err("Invalid group field".into());
            }
            let mode = item["mode"].as_str().ok_or("Missing operation")?;
            let mut expr = format!("${field}");
            match mode {
                "sum" | "avg" | "min" | "max" | "distinct" => {
                    expr = if mode == "distinct" {
                        format!("COUNT(DISTINCT {expr})")
                    } else {
                        format!("{}({expr})", mode.to_uppercase())
                    };
                    if item["nonzero"] == true {
                        r.having.push(format!("{expr} <> 0"));
                    }
                    for (key, op) in [("minimum", ">="), ("maximum", "<=")] {
                        if item[key].is_null() || item[key] == "" {
                            continue;
                        }
                        let n = item[key]
                            .as_str()
                            .ok_or("Invalid bound")?
                            .parse::<f64>()
                            .map_err(put)?;
                        if !n.is_finite() {
                            return Err("Invalid bound".into());
                        }
                        let k = format!("bound_{i}_{key}");
                        r.params[&k] = json!(n);
                        r.having.push(format!("{expr} {op} :{k}"));
                    }
                    r.measures
                        .push((expr, caption.into(), item["totalize"] != false));
                    continue;
                }
                "date" => {
                    let pattern = item["pattern"].as_str().ok_or("Missing date format")?;
                    let allowed =
                        "YYYY YY MM Q TMMonth TMMon DD TMDay TMDy D ID W WW IW HH HH12 HH24 MI";
                    if pattern.split('-').count() > 8
                        || !pattern
                            .split('-')
                            .all(|v| allowed.split_whitespace().any(|p| p == v))
                    {
                        return Err("Invalid date format".into());
                    }
                    expr = format!("TO_CHAR({expr}, '{pattern}')");
                }
                "break" | "join" => {}
                _ => return Err("Invalid operation".into()),
            }
            if !seen.insert(expr.clone()) {
                return Err("Duplicate dimension".into());
            }
            if mode != "join" && item["noBreak"] != true {
                r.levels.push(vec![]);
            }
            r.levels
                .last_mut()
                .ok_or("Missing parent")?
                .push((format!("CAST({expr} AS TEXT)"), caption.into()));
        }
        if r.levels.is_empty() {
            return Err("Keep a grouping level".into());
        }
        Ok(r)
    }
    pub fn predicate(&self, keys: &[String]) -> Result<(String, Json), String> {
        if keys.len() > 200 {
            return Err("Select up to 200 groups".into());
        }
        let mut params = json!({});
        let mut clauses = vec![];
        for (i, k) in keys.iter().enumerate() {
            let mut terms = vec![];
            for (j, (expr, v)) in self.keys.get(k).ok_or("Group expired")?.iter().enumerate() {
                if let Some(value) = v {
                    let name = format!("v{i}_{j}");
                    params[&name] = json!(value);
                    terms.push(format!("{expr} = :{name}"));
                } else {
                    terms.push(format!("{expr} IS NULL"));
                }
            }
            clauses.push(format!("({})", terms.join(" AND ")));
        }
        Ok((clauses.join(" OR "), params))
    }
    pub fn read(
        &mut self,
        table: &asqueel::Table,
        client: &mut Client,
        key: &str,
        parent: Option<&str>,
    ) -> Result<(), String> {
        let mut params = self.params.clone();
        let mut clause = None;
        let depth = if let Some(path) = parent {
            if self.loaded.contains(path) {
                return Ok(());
            }
            let (token, depth) = self.paths.get(path).ok_or("Group expired")?;
            let (filter, values) = self.predicate(std::slice::from_ref(token))?;
            params
                .as_object_mut()
                .unwrap()
                .extend(values.as_object().unwrap().clone());
            clause = Some(filter);
            depth + 1
        } else if self.tree {
            0
        } else {
            self.levels.len() - 1
        };
        if depth >= self.levels.len() {
            return Ok(());
        }
        let dims: Vec<_> = self.levels[..=depth]
            .iter()
            .flatten()
            .map(|(expr, _)| expr.clone())
            .collect();
        let mut names = vec!["nrows".to_string()];
        let mut cols = vec!["COUNT(*) AS nrows".to_string()];
        for (i, e) in dims.iter().enumerate() {
            names.push(format!("d{i}"));
            cols.push(format!("{e} AS d{i}"));
        }
        for (i, (e, _, _)) in self.measures.iter().enumerate() {
            names.push(format!("m{i}"));
            cols.push(format!("{e} AS m{i}"));
        }
        let group = dims.join(", ");
        let mut options: asqueel::Kwargs<asqueel::QueryArg> =
            kw! {columns:cols.join(", "),group_by:group.clone(),order_by:group,sqlparams:params};
        if let Some(w) = clause {
            options.push(("where", w.into()));
        }
        if !self.having.is_empty() {
            options.push(("having", self.having.join(" AND ").into()));
        }
        let result = table
            .cached(key)
            .map_err(put)?
            .query(client, options)
            .map_err(put)?;
        let records = rows(
            result,
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        )?;
        if self.tree {
            self.append(records, &dims, depth, parent)?;
            if let Some(path) = parent {
                self.loaded.insert(path.into());
            }
        } else {
            self.flat = records;
            self.viewport(0, 200)?;
        }
        Ok(())
    }
    pub fn viewport(&mut self, start: usize, count: usize) -> Result<(), String> {
        if self.tree || !(1..=1000).contains(&count) {
            return Err("Invalid window".into());
        }
        self.start = start.min(self.flat.len().saturating_sub(count));
        self.rows = Bag::new();
        let dims: Vec<_> = self
            .levels
            .iter()
            .flatten()
            .map(|(e, _)| e.clone())
            .collect();
        self.append(
            self.flat
                .iter()
                .skip(self.start)
                .take(count)
                .cloned()
                .collect(),
            &dims,
            self.levels.len() - 1,
            None,
        )
    }
    fn append(
        &mut self,
        records: Vec<Attrs>,
        dims: &[String],
        depth: usize,
        parent: Option<&str>,
    ) -> Result<(), String> {
        for (i, mut attrs) in records.into_iter().enumerate() {
            let token = format!(
                "g{}_{}",
                self.revision,
                if self.tree {
                    self.keys.len()
                } else {
                    self.start + i
                }
            );
            let terms: Terms = dims
                .iter()
                .enumerate()
                .map(|(j, e)| {
                    let value = match attrs.get(&format!("d{j}")) {
                        Some(Value::Scalar(Scalar::Str(s))) => Some(s.clone()),
                        _ => None,
                    };
                    (e.clone(), value)
                })
                .collect();
            if self.tree {
                let path = parent.map_or_else(|| token.clone(), |p| format!("{p}/{token}"));
                let caption = terms[terms.len() - self.levels[depth].len()..]
                    .iter()
                    .map(|(_, v)| v.as_deref().unwrap_or("—"))
                    .collect::<Vec<_>>()
                    .join(" · ");
                let mut meta = Bag::new();
                meta.set_item("caption", caption).map_err(put)?;
                meta.set_item("hasChildren", depth + 1 < self.levels.len())
                    .map_err(put)?;
                self.meta.set_item(&path, meta).map_err(put)?;
                self.paths.insert(path.clone(), (token.clone(), depth));
                attrs.insert("path".into(), path.into());
                if depth + 1 < self.levels.len() {
                    for (j, (_, _, total)) in self.measures.iter().enumerate() {
                        if !total {
                            attrs.shift_remove(&format!("m{j}"));
                        }
                    }
                }
            }
            self.keys.insert(token.clone(), terms);
            let mut node = BagNode::new(token, Value::default());
            node.attrs = attrs;
            self.rows.append_node(node);
        }
        Ok(())
    }
    pub fn write(&self, data: &mut Bag, reset: bool) -> Result<(), String> {
        if reset {
            let mut cells = Bag::new();
            if self.tree {
                column(&mut cells, "path", "Group", "T", "62%");
            } else {
                for (i, (_, label)) in self.levels.iter().flatten().enumerate() {
                    column(&mut cells, &format!("d{i}"), label, "T", "145px");
                }
            }
            for (i, (_, label, _)) in self.measures.iter().enumerate() {
                column(&mut cells, &format!("m{i}"), label, "N", "114px");
            }
            if self.counter {
                column(&mut cells, "nrows", "Count", "L", "72px");
            }
            let mut structure = Bag::new();
            structure.set_item("view_0.rows_0", cells).map_err(put)?;
            structure
                .set_item("info.columnsets", Bag::new())
                .map_err(put)?;
            data.set_item("selection_groups", Bag::new()).map_err(put)?;
            if self.tree {
                data.set_item("selection_group_window", Value::default())
                    .map_err(put)?;
            }
            data.set_item("selection_group_structure", structure)
                .map_err(put)?;
            let mut state = Bag::new();
            state.set_item("tree", self.tree).map_err(put)?;
            state.set_item("counter", self.counter).map_err(put)?;
            state.set_item("revision", self.revision).map_err(put)?;
            state.set_item("plan", self.plan.clone()).map_err(put)?;
            data.set_item("selection_group_state", state).map_err(put)?;
        }
        if !self.tree {
            let mut window = Bag::new();
            window
                .set_item("total", self.flat.len() as i64)
                .map_err(put)?;
            window.set_item("start", self.start as i64).map_err(put)?;
            window.set_item("revision", self.revision).map_err(put)?;
            window.set_item("sortedBy", "").map_err(put)?;
            data.set_item("selection_group_window", window)
                .map_err(put)?;
        }
        data.set_item("selection_group_metadata", self.meta.clone())
            .map_err(put)?;
        data.set_item("selection_groups", self.rows.clone())
            .map_err(put)
    }
}
