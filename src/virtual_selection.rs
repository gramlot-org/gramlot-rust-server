use crate::{
    kw,
    page_store::{PageStore, Publication, Subscription},
};
use chrono::NaiveDate;
use genro_bag::{genro_tytx::Value as Scalar, Attrs, Bag, BagNode, Value};
use postgres::{Client, NoTls};
use rust_decimal::Decimal;
use std::{cmp::Ordering, time::Instant};
/// Server-owned declaration. Nothing in this specification comes from the browser.
pub struct VirtualSelectionStore {
    pub table: fn() -> Result<asqueel::Table, String>,
    pub fields: &'static [&'static str],
    pub columns: &'static str,
    pub order_by: &'static str,
    pub limits: &'static [i64],
    pub threshold: i64,
    pub group_by: Option<&'static str>,
}

fn receive(data: &mut Bag, payload: &Attrs, _: &str) -> Result<Option<Publication>, String> {
    let mut request = Bag::new();
    for (k, v) in payload {
        request.set_item(k, v.clone()).map_err(|e| e.to_string())?;
    }
    data.set_item("request", request)
        .map_err(|e| e.to_string())?;
    Ok(None)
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
            owner,
            client: None,
            table: None,
            limit: None,
            cached: false,
            records: vec![],
            resident: vec![],
            groups: None,
            total: 0,
            revision: 0,
            seed: String::new(),
            sort: String::new(),
            timings: [0.0; 4],
        }
    }
    pub fn into_store(self) -> PageStore {
        let mut state = self.selection();
        let mut data = Bag::new();
        data.set_item("selection_groups", Bag::new()).unwrap();
        data.set_item("selection_ready", true).unwrap();
        data.set_item("selection_window", Bag::new()).unwrap();
        PageStore::new(data, &[])
            .on("request", move |data| {
                let Some(Value::Bag(request)) = data.get_item_static("request") else {
                    return Ok(());
                };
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
                    data.set_item("selection_groups", groups)?;
                }
                data.set_item("selection_window", result)
            })
            .with_subscriptions(&[Subscription {
                topic: "selection_request",
                run: receive,
            }])
    }
}
struct Selection {
    spec: VirtualSelectionStore,
    owner: String,
    client: Option<Client>,
    table: Option<asqueel::Table>,
    limit: Option<i64>,
    cached: bool,
    records: Vec<Attrs>,
    resident: Vec<Attrs>,
    groups: Option<Bag>,
    total: i64,
    revision: i64,
    seed: String,
    sort: String,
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
            self.table = Some((self.spec.table)()?);
            self.client = Some(client);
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
        let mut criteria = Vec::new();
        if !sorted.is_empty() {
            for part in sorted.split(',') {
                let Some((field, direction)) = part.split_once(':') else {
                    return Err("Invalid sort column".into());
                };
                if !self.spec.fields.contains(&field)
                    || !["a", "d"].contains(&direction)
                    || criteria.iter().any(|(f, _)| *f == field)
                {
                    return Err("Invalid sort column".into());
                }
                criteria.push((field, direction));
            }
        }
        self.connect()?;
        let client = self.client.as_mut().unwrap();
        let table = self.table.as_ref().unwrap();
        let key = format!("{}:rows", self.owner);
        let changed = refresh || self.limit != Some(limit);
        if changed {
            let tick = Instant::now();
            let selected = table
                .sql_query(kw! {})
                .count()
                .map_err(|e| e.to_string())?
                .fetch(&mut *client)
                .map_err(|e| e.to_string())?[0]
                .try_get::<_, i64>(0)
                .map_err(|e| e.to_string())?
                .min(limit);
            self.timings = [elapsed(tick), 0.0, 0.0, 0.0];
            let tick = Instant::now();
            if selected > self.spec.threshold {
                self.total=table.fetch(client,kw!{columns:self.spec.columns,order_by:self.spec.order_by,limit:limit,destinationName:key.clone()}).map_err(|e|e.to_string())?;
                self.timings[1] = elapsed(tick);
                self.cached = true;
                self.records.clear();
                self.resident.clear();
            } else {
                if self.cached {
                    asqueel::cached_fetch::cleanup(client, &self.owner)
                        .map_err(|e| e.to_string())?;
                }
                self.cached = false;
                self.records = rows(
                    table
                        .query(
                            kw! {columns:self.spec.columns,order_by:self.spec.order_by,limit:limit},
                        )
                        .map_err(|e| e.to_string())?
                        .fetch(&mut *client)
                        .map_err(|e| e.to_string())?,
                    self.spec.fields,
                )?;
                self.total = self.records.len() as i64;
            }
            self.limit = Some(limit);
            self.revision += 1;
        }
        let criteria_changed = changed || seed != self.seed || sorted != self.sort;
        let records;
        let mut window_ms = 0.0;
        let mut groups = None;
        if self.cached {
            let cached = table.cached(&key).map_err(|e| e.to_string())?;
            if changed || sorted != self.sort {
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
            if changed || seed != self.seed {
                let tick = Instant::now();
                self.total = cached
                    .search(client, (!seed.trim().is_empty()).then_some(seed.trim()))
                    .map_err(|e| e.to_string())?;
                self.timings[2] = elapsed(tick);
            }
            if criteria_changed {
                if let Some(field) = self.spec.group_by {
                    if !self.spec.fields.contains(&field)
                        || !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        return Err("Invalid grouping field".into());
                    }
                    let expr = format!("${field}");
                    let projection = format!("{expr} AS dimension, COUNT(*) AS nrows");
                    groups = Some(rows(
                        cached
                            .query(
                                client,
                                kw! {columns:projection,group_by:expr.clone(),order_by:expr},
                            )
                            .map_err(|e| e.to_string())?,
                        &["dimension", "nrows"],
                    )?);
                }
            }
            start = if criteria_changed {
                0
            } else {
                start.min((self.total - count).max(0))
            };
            let tick = Instant::now();
            records = rows(
                cached
                    .fetch(client, kw! {start:start,count:count})
                    .map_err(|e| e.to_string())?,
                self.spec.fields,
            )?;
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
                        let order = compare(&a[*field], &b[*field]);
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
mod tests {
    use super::*;
    fn invoice_table() -> Result<asqueel::Table, String> {
        use asqueel::prelude::*;
        let mut model = ModelBuilder::new();
        let mut db = model.db("test", kw! {implementation:"postgres"}).unwrap();
        let mut pkg = db
            .package("billing", kw! {sqlschema:"billing",sqlprefix:false})
            .unwrap();
        let mut table = pkg.table("invoice_row", kw! {pkey:"id"}).unwrap();
        table.column("id", kw! {dtype:"I"}).unwrap();
        table.column("state", kw! {dtype:"T"}).unwrap();
        Table::from_source(&model.finish().unwrap(), "billing.invoice_row")
            .map_err(|e| e.to_string())
    }
    #[test]
    #[ignore = "requires a disposable PostgreSQL service"]
    fn invoice_windows_and_groups_share_cache() {
        let dsn = std::env::var("ASQUEEL_PG_DSN").unwrap();
        let mut client = Client::connect(&dsn, NoTls).unwrap();
        asqueel::cached_fetch::install(&mut client).unwrap();
        client.batch_execute("CREATE SCHEMA billing;CREATE TABLE billing.invoice_row(id integer PRIMARY KEY,state text);
            INSERT INTO billing.invoice_row SELECT i, CASE WHEN i%2=0 THEN 'WA' ELSE 'VIC' END FROM generate_series(1,410429) i").unwrap();
        let mut state = VirtualSelectionStore {
            table: invoice_table,
            fields: &["id", "state"],
            columns: "$id,$state",
            order_by: "$id",
            limits: &[100, 500000],
            threshold: 100,
            group_by: Some("state"),
        }
        .selection();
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
        req.set_item("limit", "500000").unwrap();
        let first = state.window(&req).unwrap();
        assert_eq!(integer(&first, "window.total").unwrap(), 410429);
        assert_eq!(state.groups.take().unwrap().len(), 2);
        client
            .batch_execute("DROP TABLE billing.invoice_row")
            .unwrap();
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
