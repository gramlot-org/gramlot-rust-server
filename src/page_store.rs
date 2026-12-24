//! One server Bag per open page, shared by the page's dataBinder subscriptions.
use crate::{dispatch, owner, Host, Shared, PAGE_TTL};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use genro_bag::{
    events::{Change, EventKind, On},
    BagNode, WriteOptions,
};
pub use genro_bag::{Attrs, Bag, BagError, Value};
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::{mpsc, watch};

pub type Factory = fn() -> PageStore;
pub struct Controller {
    pub path: &'static str,
    pub run: fn(&mut Bag) -> Result<(), BagError>,
}

/// An application subscriber can send a result to a browser page of the same owner.
pub struct Publication {
    pub page_id: String,
    pub topic: String,
    pub payload: Attrs,
}

pub struct Subscription {
    pub topic: &'static str,
    pub run: fn(&mut Bag, &Attrs, &str) -> Result<Option<Publication>, String>,
}

type Subscriber =
    Box<dyn FnMut(&mut Bag, &str, &Attrs, &str) -> Result<Option<Publication>, String> + Send>;
type Callback = Box<dyn FnMut(&mut Bag) -> Result<(), BagError> + Send>;

pub struct PageStore {
    pub(crate) chat_files: Option<crate::attachments::ChatFiles>,
    subscriptions: Vec<Subscriber>,
    data: Bag,
    controllers: Vec<(&'static str, Callback)>,
    events: Arc<Mutex<Vec<Change>>>,
}

impl PageStore {
    pub fn new(mut data: Bag, controllers: &'static [Controller]) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::clone(&events);
        data.subscribe("page-store", On::Any, move |change: &Change| {
            if change.reason.as_deref() != Some("autocreate") {
                queue.lock().unwrap().push(change.clone());
            }
        });
        Self {
            chat_files: None,
            data,
            controllers: controllers
                .iter()
                .map(|c| (c.path, Box::new(c.run) as Callback))
                .collect(),
            subscriptions: Vec::new(),
            events,
        }
    }

    /// Register an application controller with private state owned by this page.
    pub fn on(
        mut self,
        path: &'static str,
        run: impl FnMut(&mut Bag) -> Result<(), BagError> + Send + 'static,
    ) -> Self {
        self.controllers.push((path, Box::new(run)));
        self
    }

    pub fn with_chat_files(mut self, files: crate::attachments::ChatFiles) -> Self {
        self.chat_files = Some(files);
        self
    }

    #[cfg(feature = "asqueel")]
    pub(crate) fn subscribe_with_state(mut self, callback: Subscriber) -> Self {
        self.subscriptions.push(callback);
        self
    }

    pub fn with_subscriptions(mut self, subscriptions: &'static [Subscription]) -> Self {
        self.subscriptions = subscriptions
            .iter()
            .map(|sub| {
                let f: Subscriber = Box::new(move |data, topic, payload, sender| {
                    if topic == sub.topic {
                        (sub.run)(data, payload, sender)
                    } else {
                        Ok(None)
                    }
                });
                f
            })
            .collect();
        self
    }

    fn receive(
        &mut self,
        binders: &mut HashMap<String, String>,
        message: &Json,
    ) -> Result<Vec<Json>, String> {
        let id = field(message, "binderId")?;
        if id.is_empty() {
            return Err("Empty binder ID".into());
        }
        match field(message, "op")? {
            "subscribe" => {
                let path = checked_path(field(message, "path")?, false)?;
                if binders.contains_key(id) {
                    return Err("Duplicate subscription".into());
                }
                let node = self.data.get_node(path);
                let mut snapshot = node_fields(node)?;
                snapshot["op"] = json!("snapshot");
                snapshot["binderId"] = json!(id);
                snapshot["path"] = json!("");
                snapshot["exists"] = json!(node.is_some());
                binders.insert(id.into(), path.into());
                Ok(vec![snapshot])
            }
            "unsubscribe" => {
                binders.remove(id);
                Ok(vec![])
            }
            "change" => {
                let base = binders.get(id).ok_or("Unknown binder")?;
                let relative = checked_path(field(message, "path")?, true)?;
                let path = if relative.is_empty() {
                    base.clone()
                } else {
                    format!("{base}.{relative}")
                };
                if message["fired"] != false {
                    return Err("Unsupported fired change".into());
                }
                let evt = field(message, "evt")?;
                if evt == "del" {
                    self.data.pop_node_with_reason(&path, Some(id));
                } else {
                    let Value::Object(attrs) = crate::bag::decode_field(&message["attr"])? else {
                        return Err("Expected attributes".into());
                    };
                    let value = match evt {
                        "upd_attrs" => self
                            .data
                            .get_item_static(&path)
                            .ok_or("Missing attribute target")?,
                        "ins" | "upd" | "upd_value" => {
                            crate::bag::decode_field(message.get("value").ok_or("Missing value")?)?
                        }
                        _ => return Err("Unknown change event".into()),
                    };
                    let position = match message.get("index") {
                        None | Some(Json::Null) => ">".into(),
                        Some(index) => format!("#{}", index.as_u64().ok_or("Invalid index")?),
                    };
                    self.data
                        .set_item_with(
                            &path,
                            value,
                            WriteOptions {
                                attrs: Some(attrs),
                                remove_null_attrs: false,
                                position: &position,
                                reason: Some(id),
                                ..Default::default()
                            },
                        )
                        .map_err(|e| e.to_string())?;
                }
                self.drain()?;
                Ok(vec![])
            }
            _ => Err("Unknown PageStore operation".into()),
        }
    }

    fn drain(&mut self) -> Result<(), String> {
        loop {
            let changes = std::mem::take(&mut *self.events.lock().unwrap());
            if changes.is_empty() {
                return Ok(());
            }
            for change in changes {
                let path = change.path.join(".");
                for (watched, run) in &mut self.controllers {
                    if below(watched, &path).is_some() || below(&path, watched).is_some() {
                        run(&mut self.data).map_err(|e| e.to_string())?;
                    }
                }
            }
        }
    }
}

fn node_fields(node: Option<&BagNode>) -> Result<Json, String> {
    match node {
        Some(node) => Ok(
            json!({"value":crate::bag::encode_field(&node.value)?, "attr":crate::bag::encode_field(&Value::Object(node.attrs.clone()))?}),
        ),
        None => Ok(json!({"value":null,"attr":{}})),
    }
}

fn below<'a>(path: &'a str, base: &str) -> Option<&'a str> {
    if path == base {
        Some("")
    } else {
        path.strip_prefix(base)?.strip_prefix('.')
    }
}

fn checked_path(path: &str, relative: bool) -> Result<&str, String> {
    if (relative && path.is_empty())
        || path.split('.').all(|label| {
            !label.is_empty()
                && label.trim() == label
                && !label.contains(['?', '#', '[', ']', '!', ':', '\\'])
        })
    {
        Ok(path)
    } else {
        Err("Invalid literal Bag path".into())
    }
}

fn field<'a>(message: &'a Json, key: &str) -> Result<&'a str, String> {
    message[key]
        .as_str()
        .ok_or_else(|| format!("Missing {key}"))
}

#[derive(Deserialize)]
pub(crate) struct Address {
    #[serde(rename = "pageId")]
    page_id: String,
}

pub(crate) async fn upgrade(
    State(host): Shared,
    headers: HeaderMap,
    Query(address): Query<Address>,
    ws: WebSocketUpgrade,
) -> Response {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.parse::<Uri>().ok());
    let same_origin = origin.as_ref().is_some_and(|uri| {
        matches!(uri.scheme_str(), Some("http" | "https"))
            && uri.authority().map(|s| s.as_str())
                == headers.get(header::HOST).and_then(|s| s.to_str().ok())
    });
    if !same_origin {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (outgoing, incoming) = mpsc::channel(256);
    let (stop, stopped) = watch::channel(false);
    let channel = Channel { outgoing, stop };
    let id = address.page_id;
    let owner = match owner(&headers) {
        Some(value) => value.to_owned(),
        None => return StatusCode::FORBIDDEN.into_response(),
    };
    // The page is claimed before upgrade. A failed handshake releases the claim
    // when the receiver is dropped.
    if !attach(&host, &owner, &id, &channel) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Match the Python WebSocket transport for page messages. File blocks use HTTP.
    ws.max_message_size(16 * 1024 * 1024)
        .on_upgrade(move |socket| {
            serve(socket, host, headers, id, owner, channel, incoming, stopped)
        })
}

impl Default for PageStore {
    fn default() -> Self {
        Self::new(Bag::new(), &[])
    }
}

/// One text of the channel: a PageStore message (JSON) or an RPC answer (JSONL, GC-230 §020).
enum Outgoing {
    Message(Json),
    Answer(String),
}

#[derive(Clone)]
struct Channel {
    outgoing: mpsc::Sender<Outgoing>,
    stop: watch::Sender<bool>,
}

impl Channel {
    fn send(&self, mut message: Json, page_id: &str) {
        message["pageId"] = json!(page_id);
        self.push(Outgoing::Message(message));
    }

    /// Send the RPC answer `wire` of the page `page_id` (`store_channel.py`: `with_page_id`).
    fn send_answer(&self, wire: &str, page_id: &str) {
        self.push(Outgoing::Answer(with_page_id(wire, page_id)));
    }

    fn push(&self, item: Outgoing) {
        if self.outgoing.try_send(item).is_err() {
            // A missed Bag delta requires a fresh snapshot on the next connection.
            self.stop.send_replace(true);
        }
    }
}

/// The RPC answer `wire` with `pageId` set to `target` in its envelope line: its Bag blocks stay
/// byte for byte. Translation of gramlot-py-server `store_channel.py` `with_page_id` for an answer:
/// the envelope line is canonical JSON, so the field is written after its last field.
fn with_page_id(wire: &str, target: &str) -> String {
    let (envelope_line, blocks) = wire.split_once('\n').unwrap_or((wire, ""));
    let fields = envelope_line.strip_suffix("}}").expect("an envelope line");
    let target = serde_json::to_string(target).expect("a string serialises");
    format!("{fields},\"pageId\":{target}}}}}\n{blocks}")
}

#[derive(Clone)]
pub(crate) struct Attachment {
    channel: Channel,
    binders: Arc<Mutex<HashMap<String, String>>>,
}

impl Attachment {
    fn deliver(&self, page_id: &str, change: &Change) -> Result<(), String> {
        if change.reason.as_deref() == Some("autocreate") {
            return Ok(());
        }
        let path = change.path.join(".");
        for (id, base) in self.binders.lock().unwrap().iter() {
            if Some(id) == change.reason.as_ref() {
                continue;
            }
            let node = change.after.as_ref();
            let (relative, evt, target, index) = if let Some(relative) = below(&path, base) {
                let evt = match change.kind {
                    EventKind::UpdateValueAttrs => "upd",
                    other => other.as_str(),
                };
                (relative, evt, node, Some(change.index))
            } else if let Some(child) = below(base, &path) {
                if change.kind == EventKind::UpdateAttrs {
                    continue;
                }
                let target = node
                    .and_then(|n| n.value.as_bag())
                    .and_then(|bag| bag.get_node(child));
                (
                    "",
                    if target.is_some() { "upd_value" } else { "del" },
                    target,
                    None,
                )
            } else {
                continue;
            };
            let mut reply = node_fields(target)?;
            for (key, value) in [
                ("op", json!("change")),
                ("path", json!(relative)),
                ("binderId", json!(id)),
                ("evt", json!(evt)),
                ("index", json!(index)),
                ("origin", json!(change.reason)),
            ] {
                reply[key] = value;
            }
            self.channel.send(reply, page_id);
        }
        Ok(())
    }
}

// Observe live Bag events in the page's execution thread. The socket writer
// can deliver feedback even while a synchronous application controller is busy.
fn observe(store: &mut PageStore, id: String, attachment: Option<Attachment>) {
    store.data.unsubscribe("page-store-channel", On::Any);
    if let Some(connection) = attachment {
        store
            .data
            .subscribe("page-store-channel", On::Any, move |change: &Change| {
                if connection.deliver(&id, change).is_err() {
                    connection.channel.stop.send_replace(true);
                }
            });
    }
}

fn attach(host: &Host, owner: &str, id: &str, channel: &Channel) -> bool {
    let mut pages = host.sessions.lock().unwrap();
    let Some(page) = pages
        .get_mut(id)
        .filter(|p| p.store.is_some() && p.owner == owner && !host.page_expired(id, p))
    else {
        return false;
    };
    if page
        .channel
        .as_ref()
        .is_some_and(|a| !a.channel.outgoing.is_closed())
    {
        return false;
    }
    page.channel = Some(Attachment {
        channel: channel.clone(),
        binders: Arc::default(),
    });
    page.seen = Instant::now();
    true
}

fn attached(page: &crate::Session, channel: &Channel) -> bool {
    page.channel
        .as_ref()
        .is_some_and(|a| a.channel.outgoing.same_channel(&channel.outgoing))
}

async fn serve(
    socket: WebSocket,
    host: Arc<Host>,
    headers: HeaderMap,
    root: String,
    owner: String,
    channel: Channel,
    mut incoming: mpsc::Receiver<Outgoing>,
    mut stopped: watch::Receiver<bool>,
) {
    let (mut writer, mut reader) = socket.split();
    let writer_page = root.clone();
    let writer_channel = channel.clone();
    let mut writer_stop = stopped.clone();
    let sender = tokio::spawn(async move {
        loop {
            let reply = tokio::select! {
                _ = writer_stop.changed() => break,
                item = incoming.recv() => match item {Some(item) => item, None => break}
            };
            let (text, closing) = match reply {
                Outgoing::Message(reply) => {
                    let closing = reply["op"] == "closed" && reply["pageId"] == writer_page;
                    (reply.to_string(), closing)
                }
                Outgoing::Answer(text) => (text, false),
            };
            if writer.send(Message::Text(text.into())).await.is_err() || closing {
                break;
            }
        }
        writer_channel.stop.send_replace(true);
    });
    // Attached frames share a socket but not an execution queue.
    let mut workers = HashMap::<String, mpsc::Sender<Json>>::new();
    loop {
        let frame = tokio::select! {
            _ = stopped.changed() => break,
            result = tokio::time::timeout(PAGE_TTL, reader.next()) => result.ok().flatten(),
        };
        let text = match frame {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => break,
        };
        let Ok(request) = serde_json::from_str::<Json>(text.strip_suffix("::JS").unwrap_or(&text))
        else {
            break;
        };
        let Ok(id) = field(&request, "pageId").map(str::to_owned) else {
            break;
        };
        let op = request.get("op").and_then(Json::as_str);
        {
            let mut pages = host.sessions.lock().unwrap();
            let Some(primary) = pages
                .get_mut(&root)
                .filter(|p| attached(p, &channel) && !host.page_expired(&root, p))
            else {
                break;
            };
            primary.seen = Instant::now();
        }
        if op == Some("attach") {
            if !attach(&host, &owner, &id, &channel) {
                break;
            }
            continue;
        }
        let (store, attachment) = {
            let mut pages = host.sessions.lock().unwrap();
            let Some(page) = pages.get_mut(&id) else {
                channel.send(json!({"op":"closed"}), &id);
                continue;
            };
            if !attached(page, &channel) || host.page_expired(&id, page) {
                break;
            }
            page.seen = Instant::now();
            if op == Some("detach") && id != root {
                page.channel = None;
                workers.remove(&id);
                continue;
            }
            if op == Some("cancel") {
                continue;
            }
            (
                page.store.as_ref().unwrap().clone(),
                page.channel.as_ref().unwrap().clone(),
            )
        };
        let queue = workers.entry(id.clone()).or_insert_with(|| {
            let (tx, rx) = mpsc::channel(32);
            let (host, headers, id, owner, channel) = (
                host.clone(),
                headers.clone(),
                id.clone(),
                owner.clone(),
                channel.clone(),
            );
            tokio::spawn(async move {
                if page_worker(host, headers, id, owner, store, attachment, rx)
                    .await
                    .is_err()
                {
                    channel.stop.send_replace(true);
                }
            });
            tx
        });
        if queue.try_send(request).is_err() {
            break;
        }
    }
    channel.stop.send_replace(true);
    let _ = sender.await;
    let mut pages = host.sessions.lock().unwrap();
    for page in pages.values_mut().filter(|p| attached(p, &channel)) {
        page.channel = None;
    }
}

async fn page_worker(
    host: Arc<Host>,
    headers: HeaderMap,
    id: String,
    owner: String,
    store: Arc<Mutex<PageStore>>,
    attachment: Attachment,
    mut tasks: mpsc::Receiver<Json>,
) -> Result<(), ()> {
    let channel = attachment.channel.clone();
    while let Some(request) = tasks.recv().await {
        if *channel.stop.borrow()
            || !host.sessions.lock().unwrap().get(&id).is_some_and(|p| {
                p.channel
                    .as_ref()
                    .is_some_and(|a| Arc::ptr_eq(&a.binders, &attachment.binders))
            })
        {
            break;
        }
        let op = request.get("op").and_then(Json::as_str);
        if !matches!(op, Some("publish") | None) {
            let store = store.clone();
            let attachment = attachment.clone();
            let page_id = id.clone();
            let result = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let mut store = store.lock().unwrap();
                observe(&mut store, page_id.clone(), Some(attachment.clone()));
                let mut binders = attachment.binders.lock().unwrap().clone();
                let replies = store.receive(&mut binders, &request);
                store.data.unsubscribe("page-store-channel", On::Any);
                for reply in replies? {
                    attachment.channel.send(reply, &page_id);
                }
                *attachment.binders.lock().unwrap() = binders;
                Ok(())
            })
            .await;
            if !matches!(result, Ok(Ok(()))) {
                return Err(());
            }
            continue;
        }
        if op == Some("publish") {
            let Ok(call_id) = field(&request, "id") else {
                return Err(());
            };
            let publication = validate_publication(&host, &owner, &id, &request);
            let outcome = match &publication {
                Ok(_) => Ok(genro_bag::Value::from("ok")),
                Err(err) => Err((
                    err["code"].as_str().unwrap_or_default(),
                    err["name"].as_str().unwrap_or_default(),
                    err["message"].as_str().unwrap_or_default().to_owned(),
                )),
            };
            channel.send_answer(&crate::answer(call_id, "data", outcome), &id);
            if let Ok((target, topic, payload)) = publication {
                let (host, owner, id, target, topic) = (
                    host.clone(),
                    owner.clone(),
                    id.clone(),
                    target.to_owned(),
                    topic.to_owned(),
                );
                if let Ok(Err(error)) = tokio::task::spawn_blocking(move || {
                    publish(&host, &owner, &id, &target, &topic, &payload)
                })
                .await
                {
                    eprintln!("PageStore subscriber failed: {error}");
                }
            }
        } else {
            let Ok(reply) = dispatch(&host, &headers, request).await else {
                return Err(());
            };
            channel.send_answer(&reply, &id);
        }
    }
    Ok(())
}

fn validate_publication<'a>(
    host: &Host,
    owner: &str,
    sender: &'a str,
    message: &'a Json,
) -> Result<(&'a str, &'a str, Attrs), Json> {
    let invalid = || json!({"code":"invalid_request","name":"InvalidRequest","message":"Invalid publication"});
    let topic = message["topic"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let target = match message.get("targetPageId") {
        Some(value) => value
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)?,
        None => sender,
    };
    if message.as_object().unwrap().keys().any(|k| {
        !matches!(
            k.as_str(),
            "pageId" | "id" | "topic" | "targetPageId" | "op" | "payload"
        )
    }) {
        return Err(invalid());
    }
    let Value::Object(payload) =
        crate::bag::decode_field(&message["payload"]).map_err(|_| invalid())?
    else {
        return Err(invalid());
    };
    if !host
        .sessions
        .lock()
        .unwrap()
        .get(target)
        .is_some_and(|p| p.owner == owner && !host.page_expired(target, p) && p.store.is_some())
    {
        return Err(
            json!({"code":"page_expired","name":"PageExpired","message":"Unknown or expired page"}),
        );
    }
    Ok((target, topic, payload))
}

fn publish(
    host: &Host,
    owner: &str,
    sender: &str,
    target: &str,
    topic: &str,
    payload: &Attrs,
) -> Result<(), String> {
    let (store, attachment) = {
        let mut pages = host.sessions.lock().unwrap();
        let page = pages
            .get_mut(target)
            .filter(|p| p.owner == owner && !host.page_expired(target, p))
            .ok_or("Page expired")?;
        page.seen = Instant::now();
        (
            page.store.clone().ok_or("Missing PageStore")?,
            page.channel.clone(),
        )
    };
    let mut guard = store.lock().unwrap();
    let store = &mut *guard;
    observe(store, target.into(), attachment);
    let result = (|| -> Result<_, String> {
        let mut publications = Vec::new();
        for subscriber in &mut store.subscriptions {
            if let Some(publication) = subscriber(&mut store.data, topic, payload, sender)? {
                publications.push(publication);
            }
        }
        store.drain()?;
        Ok(publications)
    })();
    store.data.unsubscribe("page-store-channel", On::Any);
    drop(guard);
    let publications = result?;
    let pages = host.sessions.lock().unwrap();
    for result in publications {
        let destination = pages
            .get(&result.page_id)
            .filter(|p| p.owner == owner && !host.page_expired(&result.page_id, p))
            .and_then(|p| p.channel.as_ref())
            .ok_or("Recipient disconnected")?;
        let message = json!({"op":"publish","topic":result.topic,"metadata":{"pageId":target},
            "payload":crate::bag::encode_field(&Value::Object(result.payload))?});
        destination.channel.send(message, &result.page_id);
    }
    Ok(())
}

/// HTTP close can precede the frame's detach message.
pub(crate) fn closed(attachment: &Attachment, id: &str) {
    attachment.channel.send(json!({"op":"closed"}), id);
}
