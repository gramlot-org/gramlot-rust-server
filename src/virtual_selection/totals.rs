use super::*;
use regex::Regex;
use serde_json::{json, Value as Json};

struct Formula<'a> {
    fields: &'a [String],
    budget: usize,
    literals: Vec<String>,
    number: Regex,
}
impl Formula<'_> {
    fn expr(&mut self, node: &Json, depth: u32) -> Result<String, String> {
        if self.budget == 0 || depth > 24 {
            return Err("Formula too complex".into());
        }
        self.budget -= 1;
        let val = node["value"].as_str().unwrap_or("");
        let op = node["operator"].as_str().unwrap_or("");
        match node["kind"].as_str() {
            Some("name")
                if self.fields.iter().any(|f| f == val)
                    && val.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                Ok(format!("${val}"))
            }
            Some("number") if self.number.is_match(val) => {
                let i = self.literals.len();
                self.literals.push(val.into());
                Ok(format!("CAST(:grid_literal_{i} AS NUMERIC)"))
            }
            Some("unary") if matches!(op, "+" | "-") => {
                Ok(format!("({op}{})", self.expr(&node["child"], depth + 1)?))
            }
            Some("binary") if matches!(op, "+" | "-" | "*" | "/" | "%") => {
                let mut left = self.expr(&node["left"], depth + 1)?;
                let mut right = self.expr(&node["right"], depth + 1)?;
                if matches!(op, "/" | "%") {
                    right = format!("NULLIF({right}, 0)")
                }
                if op == "/" {
                    left = format!("(1.0 * {left})")
                }
                Ok(format!("({left} {op} {right})"))
            }
            _ => Err("Unsupported total".into()),
        }
    }
}

impl Selection {
    pub(super) fn totals(&mut self, req: &Bag) -> Result<Value, String> {
        if !self.cached || self.reprojected || integer(req, "revision")? != self.revision {
            return Err("Selection changed".into());
        }
        let plan = text(req, "plan")?;
        if plan.len() > 32768 {
            return Err("Invalid plan".into());
        }
        let trees: Vec<Json> = serde_json::from_str(&plan).map_err(|e| e.to_string())?;
        if !(1..=64).contains(&trees.len()) {
            return Err("Invalid number of totals".into());
        }
        let fields = self.projection.fields(&self.spec);
        let mut formula = Formula {
            fields: &fields,
            budget: 512,
            literals: vec![],
            number: Regex::new(r"^(?:[0-9]{1,18}(?:\.[0-9]{0,16})?|\.[0-9]{1,16})$").unwrap(),
        };
        let mut columns = vec![];
        let mut names = vec![];
        for (i, node) in trees.iter().enumerate() {
            let name = format!("grid_sum_{i}");
            columns.push(format!("SUM({}) AS {name}", formula.expr(node, 0)?));
            names.push(name);
        }
        let mut options: asqueel::Kwargs<asqueel::QueryArg> =
            vec![("columns", columns.join(", ").into())];
        let mut params = json!({});
        if let Some(report) = self.report.as_ref().filter(|r| !r.selected.is_empty()) {
            let (clause, values) = report.predicate(&report.selected)?;
            params = values;
            options.push(("where", clause.into()));
        }
        for (i, literal) in formula.literals.into_iter().enumerate() {
            params[format!("grid_literal_{i}")] = json!(literal);
        }
        options.push(("sqlparams", params.into()));
        let key = format!("{}:rows", self.owner);
        let cache = self
            .table
            .as_ref()
            .unwrap()
            .cached(&key)
            .map_err(|e| e.to_string())?;
        let result = cache
            .query(self.client.as_mut().unwrap(), options)
            .map_err(|e| e.to_string())?;
        let keys = names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut row = rows(result, &keys)?.pop().ok_or("Missing totals")?;
        Ok(Value::List(
            names
                .iter()
                .map(|name| row.remove(name).unwrap_or_default())
                .collect(),
        ))
    }
}
