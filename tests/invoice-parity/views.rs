use crate::{bag::DataValue, Endpoint, PageState};
use postgres::{Client, NoTls};
use serde_json::{json, Value};

#[derive(Default)]
struct Identity(Option<String>);

fn views(state: &PageState, params: &Value) -> Result<DataValue, String> {
    let identity = state
        .with::<Identity, _>(|host| host.0.clone())
        .ok_or("No identity")?;
    let dsn = std::env::var("ASQUEEL_PG_DSN").unwrap();
    let mut db = Client::connect(&dsn, NoTls).map_err(|e| e.to_string())?;
    let value: String = db
        .query_one(
            "select invoice_views($1,$2,$3)",
            &[&identity, &"/invoice", &params.to_string()],
        )
        .map_err(|e| e.to_string())?
        .get(0);
    Ok(DataValue::Json(
        if matches!(params["action"].as_str(), Some("load" | "list")) {
            Value::String(value)
        } else {
            Value::Bool(true)
        },
    ))
}

pub fn check(client: &mut Client) {
    client.batch_execute(include_str!("views.sql")).unwrap();
    let endpoint = Endpoint::new("views", views);
    let alice = PageState::default();
    let bob = PageState::default();
    let list = json!({"action":"list","grid":"invoice"});
    assert!((endpoint.call)(&alice, &list).is_err());
    alice.with::<Identity, _>(|host| host.0 = Some("alice".into()));
    bob.with::<Identity, _>(|host| host.0 = Some("bob".into()));
    let layout = json!({"sets":[],"cells":[{"field":"total","name":"Net"}]});
    let save =
        json!({"action":"save","grid":"invoice","name":"Private","layout":layout.to_string()});
    (endpoint.call)(&alice, &save).unwrap();
    for op in ["default", "favorite"] {
        (endpoint.call)(
            &alice,
            &json!({"action":op,"grid":"invoice","name":"Private","enabled":true}),
        )
        .unwrap();
    }
    let DataValue::Json(value) = (endpoint.call)(&bob, &list).unwrap() else {
        panic!()
    };
    assert_eq!(value, "[]");
    let other: String = client
        .query_one(
            "select invoice_views('alice','/other',$1)",
            &[&list.to_string()],
        )
        .unwrap()
        .get(0);
    assert_eq!(other, "[]");
}
