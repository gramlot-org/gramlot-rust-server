mod projection;
mod report;
mod totals;
use crate::{
    kw,
    page_store::{PageStore, Publication},
};
use chrono::NaiveDate;
use genro_bag::{genro_tytx::Value as Scalar, Attrs, Bag, BagNode, Value};
use postgres::{Client, NoTls};
use projection::Projection;
use report::Report;
use rust_decimal::Decimal;
use std::{cmp::Ordering, time::Instant};
/// Server-owned declaration. Nothing in this specification comes from the browser.
pub struct VirtualSelectionStore {
    pub source: fn() -> Result<Bag, String>,
    pub table: &'static str,
    pub fields: &'static [&'static str],
    pub columns: &'static str,
    pub order_by: &'static str,
    pub limits: &'static [i64],
    pub threshold: i64,
    pub group_by: Option<&'static str>,
}

impl VirtualSelectionStore {
    fn selection(self) -> Selection {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).expect("OS randomness");
        let owner = format!(
            "grid_{}",
            random
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        Selection {
            spec: self,
            source: None,
            projection: Projection::default(),
            reprojected: false,
            owner,
            client: None,
            table: None,
            limit: None,
            cached: false,
            records: vec![],
            resident: vec![],
            groups: None,
            report: None,
            base_total: 0,
            total: 0,
            revision: 0,
            seed: String::new(),
            sort: String::new(),
            total_order: String::new(),
            timings: [0.0; 4],
        }
    }
    pub fn into_store(self) -> PageStore {
        let mut state = self.selection();
        let mut data = Bag::new();
        data.set_item("selection_groups", Bag::new()).unwrap();
        data.set_item("selection_group_structure", report::initial_structure())
            .unwrap();
        data.set_item("selection_ready", true).unwrap();
        data.set_item("selection_window", Bag::new()).unwrap();
        PageStore::new(data, &[]).subscribe_with_state(Box::new(
            move |data, topic, payload, page| {
                if !matches!(
                    topic,
                    "selection_request"
                        | "selection_branch"
                        | "selection_column"
                        | "selection_totals"
                ) {
                    return Ok(None);
                }
                let mut request = Bag::new();
                for (k, v) in payload {
                    request.set_item(k, v.clone()).map_err(|e| e.to_string())?;
                }
                let reply = |name: &str, payload| {
                    Ok(Some(Publication {
                        topic: name.to_owned(),
                        page_id: page.to_owned(),
                        payload,
                    }))
                };
                match topic {
                    "selection_totals" => {
                        let mut out = Attrs::new();
                        out.insert(
                            "request".into(),
                            payload.get("request").cloned().unwrap_or_default(),
                        );
                        match state.selection_totals(&request) {
                            Ok(values) => {
                                out.extend(values);
                                None
                            }
                            Err(_) => out.insert(
                                "error".into(),
                                "Cannot compute totals on this selection.".into(),
                            ),
                        };
                        return reply("selection_totals_result", out);
                    }
                    "selection_column" => {
                        if let Err(reason) = state.column(data, &request) {
                            let mut out = Attrs::new();
                            out.insert(
                                "field".into(),
                                payload
                                    .get("caption")
                                    .or_else(|| payload.get("field"))
                                    .cloned()
                                    .unwrap_or_default(),
                            );
                            out.insert("reason".into(), reason.into());
                            return reply("selection_column_error", out);
                        }
                        return Ok(None);
                    }
                    "selection_branch" => {
                        if let Err(reason) = state.branch(data, &request) {
                            data.set_item("selection_group_error", reason)
                                .map_err(|e| e.to_string())?;
                        }
                        return Ok(None);
                    }
                    _ => {}
                }
                let initial = state.table.is_none();
                let result = state.window(&request).unwrap_or_else(|error| {
                    let mut b = Bag::new();
                    b.set_item(
                        "request_id",
                        request.get_item_static("request_id").unwrap_or_default(),
                    )
                    .unwrap();
                    b.set_item("error", error).unwrap();
                    b
                });
                if let Some(groups) = state.groups.take() {
                    if let Some(report) = &state.report {
                        if let Err(reason) = report.write(data, true) {
                            data.set_item("selection_group_error", reason)
                                .map_err(|e| e.to_string())?;
                        }
                    } else {
                        data.set_item("selection_group_window", Value::default())
                            .map_err(|e| e.to_string())?;
                        data.set_item("selection_group_state", Value::default())
                            .map_err(|e| e.to_string())?;
                        data.set_item("selection_group_metadata", Value::default())
                            .map_err(|e| e.to_string())?;
                        data.set_item("selection_group_structure", report::initial_structure())
                            .map_err(|e| e.to_string())?;
                        data.set_item("selection_groups", groups)
                            .map_err(|e| e.to_string())?;
                    }
                }
                if initial && state.table.is_some() {
                    data.set_item("selection_structure", state.projection.structure())
                        .map_err(|e| e.to_string())?;
                }
                data.set_item("selection_window", result)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            },
        ))
    }
}
struct Selection {
    spec: VirtualSelectionStore,
    source: Option<Bag>,
    projection: Projection,
    reprojected: bool,
    owner: String,
    client: Option<Client>,
    table: Option<asqueel::Table>,
    limit: Option<i64>,
    cached: bool,
    records: Vec<Attrs>,
    resident: Vec<Attrs>,
    groups: Option<Bag>,
    report: Option<Report>,
    base_total: i64,
    total: i64,
    revision: i64,
    seed: String,
    sort: String,
    total_order: String,
    timings: [f64; 4],
}
fn text(b: &Bag, p: &str) -> Result<String, String> {
    match b.get_item_static(p) {
        Some(Value::Scalar(Scalar::Str(s))) => Ok(s),
        _ => Err(format!("Invalid {p}")),
    }
}
fn integer(b: &Bag, p: &str) -> Result<i64, String> {
    match b.get_item_static(p) {
        Some(Value::Scalar(Scalar::Int(v))) => Ok(v),
        _ => Err(format!("Invalid {p}")),
    }
}
fn elapsed(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
fn rows(records: Vec<postgres::Row>, fields: &[&str]) -> Result<Vec<Attrs>, String> {
    records
        .into_iter()
        .map(|row| {
            let mut attrs = Attrs::new();
            for &name in fields {
                let value = match *row
                    .columns()
                    .iter()
                    .find(|c| c.name() == name)
                    .ok_or_else(|| format!("Missing field {name}"))?
                    .type_()
                {
                    postgres::types::Type::BOOL => row
                        .try_get::<_, Option<bool>>(name)
                        .map(|v| v.map(Value::from)),
                    postgres::types::Type::FLOAT8 => row
                        .try_get::<_, Option<f64>>(name)
                        .map(|v| v.map(Value::from)),
                    postgres::types::Type::DATE => row
                        .try_get::<_, Option<NaiveDate>>(name)
                        .map(|v| v.map(|d| Scalar::Date(d).into())),
                    postgres::types::Type::NUMERIC => row
                        .try_get::<_, Option<Decimal>>(name)
                        .map(|v| v.map(|d| Scalar::Decimal(d).into())),
                    postgres::types::Type::INT8 => row
                        .try_get::<_, Option<i64>>(name)
                        .map(|v| v.map(Value::from)),
                    postgres::types::Type::INT4 => row
                        .try_get::<_, Option<i32>>(name)
                        .map(|v| v.map(Value::from)),
                    _ => row
                        .try_get::<_, Option<String>>(name)
                        .map(|v| v.map(Value::from)),
                }
                .map_err(|e| e.to_string())?;
                attrs.insert(name.into(), value.unwrap_or_default());
            }
            Ok(attrs)
        })
        .collect()
}
fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Scalar(Scalar::Str(a)), Value::Scalar(Scalar::Str(b))) => a.cmp(b),
        (Value::Scalar(Scalar::Int(a)), Value::Scalar(Scalar::Int(b))) => a.cmp(b),
        (Value::Scalar(Scalar::Decimal(a)), Value::Scalar(Scalar::Decimal(b))) => a.cmp(b),
        (Value::Scalar(Scalar::Date(a)), Value::Scalar(Scalar::Date(b))) => a.cmp(b),
        _ if a == b => Ordering::Equal,
        _ if *a == Value::default() => Ordering::Greater,
        _ if *b == Value::default() => Ordering::Less,
        _ => Ordering::Equal,
    }
}
impl Selection {
    fn connect(&mut self) -> Result<(), String> {
        if self.client.is_none() {
            let dsn =
                std::env::var("ASQUEEL_PG_DSN").map_err(|_| "Missing database configuration")?;
            let client = Client::connect(&dsn, NoTls).map_err(|e| e.to_string())?;
            let source = (self.spec.source)()?;
            self.table = Some(
                asqueel::Table::from_source(&source, self.spec.table).map_err(|e| e.to_string())?,
            );
            self.projection = Projection::new(&self.spec, &source);
            self.source = Some(source);
            self.client = Some(client);
        }
        Ok(())
    }
    fn column(&mut self, data: &mut Bag, req: &Bag) -> Result<(), String> {
        let mut next = self.projection.clone();
        if next.change(
            &self.spec,
            self.source.as_ref().ok_or("Selection is not ready")?,
            req,
        )? {
            let limit = self.limit.ok_or("Selection is not ready")?;
            self.materialize(&next, limit, self.cached).map_err(|_| {
                "The database could not compute this field for the current selection."
            })?;
            self.reprojected = true;
            if let Some(report) = &mut self.report {
                report.branch_total = None;
            }
            self.revision += 1;
            let mut event = Bag::new();
            event
                .set_item("branch_revision", self.revision)
                .map_err(|e| e.to_string())?;
            data.set_item("selection_window", event)
                .map_err(|e| e.to_string())?;
        }
        self.projection = next;
        data.set_item("selection_structure", self.projection.structure())
            .map_err(|e| e.to_string())
    }
    fn materialize(
        &mut self,
        projection: &Projection,
        limit: i64,
        cached: bool,
    ) -> Result<(), String> {
        let client = self.client.as_mut().unwrap();
        let table = self.table.as_ref().unwrap();
        let (columns, params) = projection.query(&self.spec);
        let mut options: asqueel::Kwargs<asqueel::QueryArg> =
            kw! {columns:columns,order_by:self.spec.order_by,limit:limit,sqlparams:params};
        if cached {
            options.push(("destinationName", format!("{}:rows", self.owner).into()));
            self.total = table.fetch(client, options).map_err(|e| e.to_string())?;
            self.records.clear();
            self.resident.clear();
        } else {
            let fields = projection.fields(&self.spec);
            let records = table
                .query(options)
                .map_err(|e| e.to_string())?
                .fetch(&mut *client)
                .map_err(|e| e.to_string())?;
            let result = rows(
                records,
                &fields.iter().map(String::as_str).collect::<Vec<_>>(),
            )?;
            if self.cached {
                asqueel::cached_fetch::cleanup(client, &self.owner).map_err(|e| e.to_string())?;
            }
            self.records = result;
            self.total = self.records.len() as i64;
            self.report = None;
        }
        self.cached = cached;
        Ok(())
    }
    fn branch(&mut self, data: &mut Bag, req: &Bag) -> Result<(), String> {
        let Some(current) = self.report.as_mut() else {
            return Ok(());
        };
        if req.get_item_static("revision").is_some()
            && integer(req, "revision")? != current.revision
        {
            return Ok(());
        }
        let key = format!("{}:rows", self.owner);
        let table = self.table.as_ref().ok_or("Missing selection")?;
        let client = self.client.as_mut().ok_or("Missing connection")?;
        let clear;
        if req.get_item_static("plan").is_some() {
            let flag = |name| match req.get_item_static(name) {
                Some(Value::Scalar(Scalar::Bool(v))) => Ok(v),
                _ => Err("Invalid group option"),
            };
            let mut next = Report::new(
                self.spec.fields,
                text(req, "plan")?,
                flag("tree")?,
                flag("counter")?,
                current.revision + 1,
            )?;
            next.read(table, client, &key, None)?;
            clear = !current.selected.is_empty();
            next.write(data, true)?;
            *current = next;
        } else if let Some(Value::List(items)) = req.get_item_static("keys") {
            let keys = items
                .into_iter()
                .map(|value| match value {
                    Value::Scalar(Scalar::Str(s)) => Ok(s),
                    _ => Err("Invalid key"),
                })
                .collect::<Result<Vec<_>, _>>()?;
            if keys == current.selected {
                return Ok(());
            }
            current.predicate(&keys)?;
            current.selected = keys;
            current.branch_total = None;
            clear = true;
        } else {
            if req.get_item_static("path").is_some() {
                current.read(table, client, &key, Some(&text(req, "path")?))?;
            } else {
                current.viewport(
                    integer(req, "start")?
                        .try_into()
                        .map_err(|_| "Invalid start")?,
                    integer(req, "count")?
                        .try_into()
                        .map_err(|_| "Invalid count")?,
                )?;
            }
            return current.write(data, false);
        }
        if clear {
            self.revision += 1;
            let mut frame = Bag::new();
            frame
                .set_item("branch_revision", self.revision)
                .map_err(|e| e.to_string())?;
            data.set_item("selection_window", frame)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn window(&mut self, request: &Bag) -> Result<Bag, String> {
        let limit_text = text(request, "limit")?;
        let limit = limit_text.parse::<i64>().map_err(|_| "Invalid limit")?;
        let mut start = integer(request, "start")?;
        let count = integer(request, "count")?;
        if !self.spec.limits.contains(&limit)
            || limit.to_string() != limit_text
            || start < 0
            || !(1..=1000).contains(&count)
        {
            return Err("Invalid selection bounds".into());
        }
        let refresh = match request.get_item_static("refresh") {
            None => false,
            Some(Value::Scalar(Scalar::Bool(b))) => b,
            _ => return Err("Invalid refresh".into()),
        };
        let seed = text(request, "seed")?;
        let sorted = text(request, "sorted_by")?;
        self.connect()?;
        let aliases = self.projection.fields(&self.spec);
        let fields = aliases.iter().map(String::as_str).collect::<Vec<_>>();
        let mut criteria: Vec<(String, &str)> = Vec::new();
        if !sorted.is_empty() {
            for part in sorted.split(',') {
                let Some((field, direction)) = part.split_once(':') else {
                    return Err("Invalid sort column".into());
                };
                if !fields.contains(&field)
                    || !["a", "d"].contains(&direction)
                    || criteria.iter().any(|(f, _)| *f == field)
                {
                    return Err("Invalid sort column".into());
                }
                criteria.push((self.projection.getter(field).to_owned(), direction));
            }
        }

        let key = format!("{}:rows", self.owner);
        let changed = refresh || self.limit != Some(limit);
        if changed {
            let tick = Instant::now();
            let selected = self
                .table
                .as_ref()
                .unwrap()
                .sql_query(kw! {})
                .count()
                .map_err(|e| e.to_string())?
                .fetch(self.client.as_mut().unwrap())
                .map_err(|e| e.to_string())?[0]
                .try_get::<_, i64>(0)
                .map_err(|e| e.to_string())?
                .min(limit);
            self.timings = [elapsed(tick), 0.0, 0.0, 0.0];
            let tick = Instant::now();
            self.materialize(
                &self.projection.clone(),
                limit,
                selected > self.spec.threshold,
            )?;
            if self.cached {
                self.timings[1] = elapsed(tick);
            }
            self.limit = Some(limit);
            self.revision += 1;
        }
        let client = self.client.as_mut().unwrap();
        let table = self.table.as_ref().unwrap();
        let criteria_changed = changed
            || (!self.cached && self.reprojected)
            || seed != self.seed
            || sorted != self.sort;
        let records;
        let mut window_ms = 0.0;
        let mut groups: Option<Vec<Attrs>> = None;
        if self.cached {
            let cached = table.cached(&key).map_err(|e| e.to_string())?;
            if changed || self.reprojected || sorted != self.sort {
                let tick = Instant::now();
                let order = criteria
                    .iter()
                    .map(|(f, d)| format!("\"{f}\" {}", if *d == "a" { "ASC" } else { "DESC" }))
                    .collect::<Vec<_>>()
                    .join(", ");
                cached
                    .sort(client, (!order.is_empty()).then_some(order.as_str()))
                    .map_err(|e| e.to_string())?;
                self.timings[3] = elapsed(tick);
            }
            if changed || self.reprojected || seed != self.seed {
                let tick = Instant::now();
                self.total = cached
                    .search(client, (!seed.trim().is_empty()).then_some(seed.trim()))
                    .map_err(|e| e.to_string())?;
                self.timings[2] = elapsed(tick);
            }
            if changed || self.reprojected || seed != self.seed {
                self.base_total = self.total;
            }
            if changed || seed != self.seed {
                if let Some(field) = self.spec.group_by {
                    let (plan, tree, counter, revision) = match &self.report {
                        Some(old) => (old.plan.clone(), old.tree, old.counter, old.revision + 1),
                        None => (
                            serde_json::json!([{"field":field,"mode":"break","caption":field}])
                                .to_string(),
                            true,
                            true,
                            1,
                        ),
                    };
                    let mut report = Report::new(self.spec.fields, plan, tree, counter, revision)?;
                    report.read(table, client, &key, None)?;
                    self.groups = Some(report.rows.clone());
                    self.report = Some(report);
                }
            }
            self.total = self.base_total;
            let mut filter = None;
            if let Some(report) = self.report.as_mut().filter(|r| !r.selected.is_empty()) {
                let (clause, params) = report.predicate(&report.selected)?;
                let opts: asqueel::Kwargs<asqueel::QueryArg> =
                    vec![("where", clause.into()), ("sqlparams", params.into())];
                self.total = match report.branch_total {
                    Some(total) => total,
                    None => {
                        let total = cached
                            .count(client, opts.clone())
                            .map_err(|e| e.to_string())?;
                        report.branch_total = Some(total);
                        total
                    }
                };
                filter = Some(opts);
            }
            start = if criteria_changed {
                0
            } else {
                start.min((self.total - count).max(0))
            };
            let tick = Instant::now();
            records = if let Some(mut opts) = filter {
                let column_names = fields
                    .iter()
                    .map(|f| format!("${f}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut order = criteria
                    .iter()
                    .map(|(f, d)| format!("${f} {}", if *d == "a" { "ASC" } else { "DESC" }))
                    .collect::<Vec<_>>();
                order.push(column_names.clone());
                self.total_order = order.join(", ");
                opts.extend([
                    ("columns", column_names.into()),
                    ("order_by", order.join(", ").into()),
                    ("offset", start.into()),
                    ("limit", count.into()),
                ]);
                rows(
                    cached.query(client, opts).map_err(|e| e.to_string())?,
                    &fields,
                )?
            } else {
                let mut order = criteria
                    .iter()
                    .map(|(f, d)| format!("${f} {}", if *d == "a" { "ASC" } else { "DESC" }))
                    .collect::<Vec<_>>();
                order.push("$_rowidx".to_owned());
                self.total_order = order.join(", ");
                rows(
                    cached
                        .fetch(client, kw! {start:start,count:count})
                        .map_err(|e| e.to_string())?,
                    &fields,
                )?
            };
            window_ms = elapsed(tick);
        } else {
            if criteria_changed {
                let tick = Instant::now();
                let tokens = seed
                    .split_whitespace()
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>();
                self.resident = self
                    .records
                    .iter()
                    .filter(|row| {
                        let text = row
                            .values()
                            .filter_map(|v| {
                                if let Value::Scalar(Scalar::Str(s)) = v {
                                    Some(s.as_str())
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_lowercase();
                        tokens.iter().all(|t| text.contains(t))
                    })
                    .cloned()
                    .collect();
                self.timings[2] = elapsed(tick);
                let tick = Instant::now();
                self.resident.sort_by(|a, b| {
                    for (field, direction) in &criteria {
                        let order = compare(&a[field], &b[field]);
                        if order != Ordering::Equal {
                            return if *direction == "a" {
                                order
                            } else {
                                order.reverse()
                            };
                        }
                    }
                    Ordering::Equal
                });
                self.timings[3] = elapsed(tick);
                self.total = self.resident.len() as i64;
            }
            if changed || seed != self.seed {
                if let Some(field) = self.spec.group_by {
                    let mut counts: Vec<(Value, i64)> = Vec::new();
                    for record in &self.resident {
                        let value = record.get(field).ok_or("Invalid grouping column")?;
                        if let Some((_, n)) = counts.iter_mut().find(|(key, _)| key == value) {
                            *n += 1;
                        } else {
                            counts.push((value.clone(), 1));
                        }
                    }
                    groups = Some(
                        counts
                            .into_iter()
                            .map(|(value, n)| {
                                let mut attrs = Attrs::new();
                                attrs.insert("dimension".into(), value);
                                attrs.insert("nrows".into(), Value::from(n));
                                attrs
                            })
                            .collect(),
                    );
                }
            }
            records = self.resident.clone();
            start = 0;
        }
        if criteria_changed && !changed {
            self.revision += 1;
        }
        self.seed = seed;
        self.sort = sorted.clone();
        let mut bag = Bag::new();
        for (i, attrs) in records.into_iter().enumerate() {
            let mut n = BagNode::new(format!("r{}", start + i as i64), Value::default());
            n.attrs = attrs;
            bag.append_node(n);
        }
        let mut result = Bag::new();
        if let Some(group_rows) = groups {
            let mut grouped = Bag::new();
            for (i, attrs) in group_rows.into_iter().enumerate() {
                let mut n = BagNode::new(format!("g{i}"), Value::default());
                n.attrs = attrs;
                grouped.append_node(n);
            }
            self.groups = Some(grouped);
        }
        let put = |e: genro_bag::BagError| e.to_string();
        result
            .set_item(
                "request_id",
                request.get_item_static("request_id").unwrap_or_default(),
            )
            .map_err(put)?;
        self.reprojected = false;
        result
            .set_item("window.sum_columns", self.cached)
            .map_err(put)?;
        result.set_item("rows", bag).map_err(put)?;
        for (k, v) in [
            ("start", start),
            ("total", self.total),
            ("revision", self.revision),
        ] {
            result.set_item(&format!("window.{k}"), v).map_err(put)?;
        }
        result.set_item("window.sortedBy", sorted).map_err(put)?;
        result
            .set_item(
                "mode",
                if self.cached {
                    "cachedFetch"
                } else {
                    "resident"
                },
            )
            .map_err(put)?;
        result
            .set_item("threshold", self.spec.threshold)
            .map_err(put)?;
        result.set_item("window_ms", window_ms).map_err(put)?;
        for (key, value) in ["count_ms", "materialize_ms", "search_ms", "sort_ms"]
            .into_iter()
            .zip(self.timings)
        {
            result.set_item(key, value).map_err(put)?;
        }
        Ok(result)
    }
}
impl Drop for Selection {
    fn drop(&mut self) {
        if let Some(mut client) = self.client.take() {
            let cached = self.cached;
            let owner = self.owner.clone();
            // Host disposal can run on a Tokio worker. The synchronous PostgreSQL
            // client and its runtime must be closed outside that async context.
            std::thread::spawn(move || {
                if cached {
                    if let Err(error) = asqueel::cached_fetch::cleanup(&mut client, &owner) {
                        eprintln!("Cache cleanup failed: {error}");
                    }
                }
                drop(client);
            });
        }
    }
}

#[cfg(test)]
#[path = "../tests/invoice-parity/views.rs"]
mod invoice_views;

#[cfg(test)]
mod tests {
    use super::*;
    fn invoice_source() -> Result<genro_bag::Bag, String> {
        use asqueel::prelude::*;
        let mut model = ModelBuilder::new();
        let mut db = model.db("test", kw! {implementation:"postgres"}).unwrap();
        let mut pkg = db
            .package("billing", kw! {sqlschema:"billing",sqlprefix:false})
            .unwrap();
        let mut table = pkg.table("invoice_row", kw! {pkey:"id"}).unwrap();
        table.column("id", kw! {dtype:"I"}).unwrap();
        table.column("state", kw! {dtype:"T"}).unwrap();
        table.column("issued", kw! {dtype:"D"}).unwrap();
        table.column("qty", kw! {dtype:"I"}).unwrap();
        let mut detail = pkg.table("detail", kw! {pkey:"id"}).unwrap();
        detail.column("id", kw! {dtype:"I"}).unwrap();
        detail
            .column("parent_id", kw! {dtype:"I"})
            .unwrap()
            .relation("billing.invoice_row.id", kw! {relation_name:"details"})
            .unwrap();
        detail.column("amount", kw! {dtype:"N"}).unwrap();
        detail.column("label", kw! {dtype:"T"}).unwrap();
        model.finish().map_err(|e| e.to_string())
    }
    #[test]
    #[ignore = "requires a disposable PostgreSQL service"]
    fn invoice_windows_and_groups_share_cache() {
        let dsn = std::env::var("ASQUEEL_PG_DSN").unwrap();
        let mut client = Client::connect(&dsn, NoTls).unwrap();
        invoice_views::check(&mut client);
        asqueel::cached_fetch::install(&mut client).unwrap();
        client.batch_execute("CREATE SCHEMA billing;CREATE TABLE billing.invoice_row(id integer PRIMARY KEY,state text,issued date,qty integer DEFAULT 2);CREATE TABLE billing.detail(id integer PRIMARY KEY,parent_id integer,amount numeric,label text);INSERT INTO billing.detail VALUES (1,1,2.50,'A'),(2,1,3.50,'B');CREATE INDEX ON billing.detail(parent_id);
            INSERT INTO billing.invoice_row SELECT i, CASE WHEN i%2=0 THEN 'WA' ELSE 'VIC' END,CASE WHEN i%3=0 THEN NULL ELSE DATE '2022-01-02' END FROM generate_series(1,410429) i").unwrap();
        let mut state = VirtualSelectionStore {
            source: invoice_source,
            table: "billing.invoice_row",
            fields: &["id", "state", "issued"],
            columns: "$id,$state,$issued",
            order_by: "$id",
            limits: &[100, 500, 500000],
            threshold: 100,
            group_by: Some("state"),
        }
        .selection();
        let source = invoice_source().unwrap();
        let root = crate::asqueel_relations::relation_level(
            &source,
            &["billing.invoice_row"],
            &serde_json::json!({"table":"billing.invoice_row"}),
        )
        .unwrap();
        let Value::Object(cell) = &root.get_node("state").unwrap().attrs["fieldcellattr"] else {
            panic!()
        };
        assert_eq!(cell["dtype"], Value::from("T"));
        assert!(!cell.contains_key("sqlcolumn"));
        let tree = crate::asqueel_relations::relation_level(
            &source,
            &["billing.invoice_row"],
            &serde_json::json!({"table":"billing.invoice_row","path":"@details"}),
        )
        .unwrap();
        assert!(!tree
            .get_node("amount")
            .unwrap()
            .attrs
            .contains_key("fieldcellattr"));
        assert_eq!(
            tree.get_node("amount").unwrap().attrs["many_path"],
            Value::from("details")
        );
        assert_eq!(
            crate::asqueel_relations::column_path(&source, "billing.detail", "@parent_id").unwrap(),
            "parent_id"
        );
        let mut req = Bag::new();
        for (k, v) in [
            ("limit", "500000"),
            ("seed", ""),
            ("sorted_by", ""),
            ("request_id", "a"),
        ] {
            req.set_item(k, v).unwrap();
        }
        req.set_item("start", 0_i64).unwrap();
        req.set_item("count", 200_i64).unwrap();
        req.set_item("limit", "100").unwrap();
        let small = state.window(&req).unwrap();
        assert_eq!(integer(&small, "window.total").unwrap(), 100);
        assert_eq!(state.groups.take().unwrap().len(), 2);
        req.set_item("limit", "500").unwrap();
        state.window(&req).unwrap();
        let mut data = Bag::new();
        let mut col = Bag::new();
        col.set_item("placement", "after").unwrap();
        col.set_item("field", "qty").unwrap();
        state.column(&mut data, &col).unwrap();
        state.window(&req).unwrap();
        let mut total = Bag::new();
        total.set_item("revision", state.revision).unwrap();
        total.set_item("plan",r#"[{"kind":"name","value":"qty"},{"kind":"binary","operator":"*","left":{"kind":"name","value":"qty"},"right":{"kind":"number","value":"1.5"}}]"#).unwrap();
        assert_eq!(
            state.totals(&total).unwrap(),
            Value::List(vec![
                1000_i64.into(),
                Scalar::Decimal(Decimal::new(1500, 0)).into()
            ])
        );
        col.set_item("field", "@details.amount").unwrap();
        col.set_item("operations", "sum").unwrap();
        state.column(&mut data, &col).unwrap();
        assert!(state.totals(&total).is_err());
        let alias = state
            .projection
            .fields(&state.spec)
            .into_iter()
            .find(|f| f.starts_with("agg_"))
            .unwrap();
        let result = state.window(&req).unwrap();
        let first = result.get_node("rows.r0").unwrap();
        assert_eq!(
            first.attrs[&alias],
            Value::from(Scalar::Decimal(Decimal::new(6, 0)))
        );
        let mut select = Bag::new();
        select
            .set_item("keys", Value::List(vec!["g1_0".into()]))
            .unwrap();
        state.branch(&mut data, &select).unwrap();
        let subset = state.window(&req).unwrap();
        assert_eq!(integer(&subset, "window.total").unwrap(), 250);
        total.set_item("revision", state.revision).unwrap();
        let expected = Value::List(vec![
            500_i64.into(),
            Scalar::Decimal(Decimal::new(750, 0)).into(),
        ]);
        assert_eq!(state.totals(&total).unwrap(), expected);
        let mut part = total.clone();
        part.set_item("subtotal", Value::List(vec!["state".into()]))
            .unwrap();
        part.set_item("start", 200_i64).unwrap();
        part.set_item("count", 50_i64).unwrap();
        let reply = state.selection_totals(&part).unwrap();
        let Value::Object(closed) = &reply["subtotals"] else {
            panic!()
        };
        assert_eq!(closed.len(), 1);
        let Value::List(items) = &closed["249"] else {
            panic!()
        };
        let Value::Object(item) = &items[0] else {
            panic!()
        };
        assert_eq!(
            item["values"],
            Value::List(vec![
                Scalar::Decimal(Decimal::from(500)).into(),
                Scalar::Decimal(Decimal::from(750)).into()
            ])
        );
        part.set_item("start", 0_i64).unwrap();
        assert_eq!(
            state.selection_totals(&part).unwrap()["subtotals"],
            Value::Object(Attrs::new())
        );
        col.set_item("field", "@details.label").unwrap();
        col.set_item("operations", "join").unwrap();
        col.set_item("separator", " | ").unwrap();
        state.column(&mut data, &col).unwrap();
        let result = state.window(&req).unwrap();
        assert_eq!(integer(&result, "window.total").unwrap(), 250);
        total.set_item("revision", state.revision).unwrap();
        assert_eq!(state.totals(&total).unwrap(), expected);
        select.set_item("keys", Value::List(vec![])).unwrap();
        state.branch(&mut data, &select).unwrap();
        let result = state.window(&req).unwrap();
        assert!(result
            .get_node("rows.r0")
            .unwrap()
            .attrs
            .values()
            .any(|v| *v == Value::from("A | B") || *v == Value::from("B | A")));
        col.set_item("operations", "sum").unwrap();
        assert!(state.column(&mut data, &col).is_err());
        let mut grouped = Bag::new();
        grouped
            .set_item("plan", include_str!("../tests/invoice-parity/groups.json"))
            .unwrap();
        grouped.set_item("tree", false).unwrap();
        grouped.set_item("counter", true).unwrap();
        state.branch(&mut data, &grouped).unwrap();
        assert_eq!(integer(&data, "selection_group_window.total").unwrap(), 4);
        drop(state);
        let mut state = VirtualSelectionStore {
            source: invoice_source,
            table: "billing.invoice_row",
            fields: &["id", "state", "issued"],
            columns: "$id,$state,$issued",
            order_by: "$id",
            limits: &[500000],
            threshold: 100,
            group_by: Some("state"),
        }
        .selection();
        req.set_item("limit", "500000").unwrap();
        let first = state.window(&req).unwrap();
        assert_eq!(integer(&first, "window.total").unwrap(), 410429);
        assert_eq!(state.groups.take().unwrap().len(), 2);
        client
            .batch_execute("DROP TABLE billing.invoice_row")
            .unwrap();
        let mut branch = Bag::new();
        let mut data = Bag::new();
        branch.set_item("plan",r#"[{"field":"state","mode":"break","caption":"State"},{"field":"id","mode":"sum","caption":"Amount"}]"#).unwrap();
        branch.set_item("tree", false).unwrap();
        branch.set_item("counter", true).unwrap();
        state.branch(&mut data, &branch).unwrap();
        assert_eq!(integer(&data, "selection_group_window.total").unwrap(), 2);
        let mut cached_col = Bag::new();
        cached_col.set_item("placement", "remove").unwrap();
        cached_col.set_item("field", "state").unwrap();
        state.column(&mut data, &cached_col).unwrap();
        cached_col.set_item("placement", "after").unwrap();
        state.column(&mut data, &cached_col).unwrap();
        cached_col.set_item("field", "qty").unwrap();
        assert!(state.column(&mut data, &cached_col).is_err());
        assert_eq!(
            integer(&state.window(&req).unwrap(), "window.total").unwrap(),
            410429
        );
        let mut choose = Bag::new();
        choose
            .set_item("keys", Value::List(vec!["g2_0".into()]))
            .unwrap();
        state.branch(&mut data, &choose).unwrap();
        let subset = state.window(&req).unwrap();
        assert_eq!(integer(&subset, "window.total").unwrap(), 205215);
        choose.set_item("keys", Value::List(vec![])).unwrap();
        state.branch(&mut data, &choose).unwrap();
        branch.set_item("tree", true).unwrap();
        branch.set_item("plan",r#"[{"field":"state","mode":"break","caption":"State"},{"field":"issued","mode":"date","pattern":"YYYY-MM","caption":"Month"},{"field":"id","mode":"sum","caption":"Amount"}]"#).unwrap();
        state.branch(&mut data, &branch).unwrap();
        let mut open = Bag::new();
        open.set_item("path", "g3_0").unwrap();
        state.branch(&mut data, &open).unwrap();
        assert_eq!(
            text(&data, "selection_group_metadata.g3_0/g3_2.caption").unwrap(),
            "2022-01"
        );
        choose
            .set_item("keys", Value::List(vec!["g3_3".into()]))
            .unwrap();
        state.branch(&mut data, &choose).unwrap();
        assert_eq!(
            integer(&state.window(&req).unwrap(), "window.total").unwrap(),
            68405
        );
        choose.set_item("keys", Value::List(vec![])).unwrap();
        state.branch(&mut data, &choose).unwrap();
        req.set_item("start", 410229_i64).unwrap();
        let last = state.window(&req).unwrap();
        assert_eq!(integer(&last, "window.start").unwrap(), 410229);
        req.set_item("seed", "WA").unwrap();
        let filtered = state.window(&req).unwrap();
        assert_eq!(integer(&filtered, "window.total").unwrap(), 205214);
        let groups = state.groups.take().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(
            client
                .query_one(
                    "SELECT COUNT(*) FROM _asql_._asql_cached_fetch WHERE owner=$1",
                    &[&state.owner]
                )
                .unwrap()
                .get::<_, i64>(0),
            1
        );
    }
}
