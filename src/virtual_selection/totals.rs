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
    #[cfg(test)]
    pub(super) fn totals(&mut self, req: &Bag) -> Result<Value, String> {
        Ok(self.selection_totals(req)?.remove("values").unwrap())
    }

    pub(super) fn selection_totals(&mut self, req: &Bag) -> Result<Attrs, String> {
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
        let fields = self.projection.numeric_fields();
        let mut formula = Formula {
            fields: &fields,
            budget: 512,
            literals: vec![],
            number: Regex::new(r"^(?:[0-9]{1,18}(?:\.[0-9]{0,16})?|\.[0-9]{1,16})$").unwrap(),
        };
        let mut columns = vec![];
        let mut names = vec![];
        let mut detail = vec![];
        for (i, node) in trees.iter().enumerate() {
            let name = format!("grid_sum_{i}");
            let expression = formula.expr(node, 0)?;
            columns.push(format!("SUM({expression}) AS {name}"));
            detail.push(format!("CAST(({expression}) AS NUMERIC) AS {name}"));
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
            .query(self.client.as_mut().unwrap(), options.clone())
            .map_err(|e| e.to_string())?;
        let keys = names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut row = rows(result, &keys)?.pop().ok_or("Missing totals")?;
        let mut response = Attrs::new();
        response.insert(
            "values".into(),
            Value::List(
                names
                    .iter()
                    .map(|name| row.remove(name).unwrap_or_default())
                    .collect(),
            ),
        );
        if let Some(groups) = req.get_item_static("subtotal") {
            let Value::List(groups) = groups else {
                return Err("Invalid subtotal fields".into());
            };
            let start = integer(req, "start")?;
            let count = integer(req, "count")?;
            if groups.is_empty()
                || groups.len() > 64
                || start < 0
                || !(1..=1000).contains(&count)
                || start > self.total - count
            {
                return Err("Invalid subtotal window".into());
            }
            let allowed = self.projection.fields(&self.spec);
            let mut dimensions = Vec::new();
            for (i, g) in groups.into_iter().enumerate() {
                let Value::Scalar(Scalar::Str(field)) = g else {
                    return Err("Invalid field".into());
                };
                if !allowed.contains(&field)
                    || fields.contains(&field)
                    || dimensions.contains(&field)
                {
                    return Err("Invalid subtotal".into());
                }
                let name = format!("dimension_{i}");
                detail.push(format!("${} AS {name}", self.projection.getter(&field)));
                names.push(name);
                dimensions.push(field);
            }
            options[0].1 = detail.join(", ").into();
            options.push(("order_by", self.total_order.clone().into()));
            let end = start + count;
            let mut stop = self.total.min(end.saturating_add(1));
            let size = names.len() - dimensions.len();
            let keys = names.iter().map(String::as_str).collect::<Vec<_>>();
            let mut closed = Attrs::new();
            let mut runs =
                vec![(Value::default(), -1_i64, vec![Decimal::ZERO; size]); dimensions.len()];
            while stop > 0 {
                let offset = (stop - 2048).max(0);
                let mut opts = options.clone();
                opts.extend([("offset", offset.into()), ("limit", (stop - offset).into())]);
                let records = rows(
                    cache
                        .query(self.client.as_mut().unwrap(), opts)
                        .map_err(|e| e.to_string())?,
                    &keys,
                )?;
                if records.len() as i64 != stop - offset {
                    return Err("Selection changed".into());
                }
                for (i, record) in records.into_iter().enumerate().rev() {
                    let pos = offset + i as i64;
                    for (i, field) in dimensions.iter().enumerate() {
                        let (value, last, sums) = &mut runs[i];
                        let current = &record[&names[size + i]];
                        if *last < 0 || *value != *current {
                            *last = pos;
                            *value = current.clone();
                            sums.fill(Decimal::ZERO);
                        }
                        if !(start..end).contains(last) {
                            continue;
                        }
                        for (j, sum) in sums.iter_mut().enumerate() {
                            if let Value::Scalar(Scalar::Decimal(v)) = &record[&names[j]] {
                                *sum = sum.checked_add(*v).ok_or("Subtotal overflow")?;
                            }
                        }
                        let key = last.to_string();
                        if !closed.contains_key(&key) {
                            closed.insert(key.clone(), Value::List(vec![]));
                        }
                        let Some(Value::List(items)) = closed.get_mut(&key) else {
                            unreachable!()
                        };
                        let field_value = Value::from(field.as_str());
                        let data = Value::Object(Attrs::from([
                            ("field".to_string(), field_value.clone()),
                            (
                                "values".to_string(),
                                Value::List(
                                    sums.iter().map(|v| Scalar::Decimal(*v).into()).collect(),
                                ),
                            ),
                        ]));
                        if let Some(old) = items
                            .iter_mut()
                            .find(|item| matches!(item,Value::Object(m) if m["field"]==field_value))
                        {
                            *old = data;
                        } else {
                            items.push(data);
                        }
                    }
                    if pos < start && runs.iter().all(|(_, p, _)| !(start..end).contains(p)) {
                        stop = 0;
                        break;
                    }
                }
                stop = stop.min(offset);
            }
            response.insert("subtotals".into(), Value::Object(closed));
        }
        Ok(response)
    }
}
