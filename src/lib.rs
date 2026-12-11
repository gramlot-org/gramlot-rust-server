//! Local HTTP adapter for Gramlot pages authored in Rust.
#[cfg(feature = "tree")]
pub mod asqueel_relations;
#[cfg(feature = "tree")]
pub mod tree_store;
pub mod attachments;
pub mod bag;
pub mod page_store;
pub mod recipe;
pub mod upload;

pub use genro_toolbox::kw;

use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use recipe::{recipe, El};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Application state owned by one page session. The host drops it on close or expiry.
#[derive(Default, Clone)]
pub struct PageState(Arc<Mutex<HashMap<std::any::TypeId, Box<dyn std::any::Any + Send>>>>);
impl PageState {
    pub fn with<T: Default + Send + 'static, R>(&self, work: impl FnOnce(&mut T) -> R) -> R {
        let mut all = self.0.lock().unwrap();
        let entry = all
            .entry(std::any::TypeId::of::<T>())
            .or_insert_with(|| Box::<T>::default());
        work(
            entry
                .downcast_mut::<T>()
                .expect("state type matches its key"),
        )
    }
}
pub struct Endpoint {
    pub name: &'static str,
    pub call: fn(&PageState, &Value) -> Result<bag::DataValue, String>,
    auth: Option<&'static str>,
    error_name: &'static str,
}

impl Endpoint {
    pub const fn new(
        name: &'static str,
        call: fn(&PageState, &Value) -> Result<bag::DataValue, String>,
    ) -> Self {
        Self {
            name,
            call,
            auth: None,
            error_name: "EndpointError",
        }
    }

    pub const fn auth(mut self, rule: &'static str) -> Self {
        self.auth = Some(rule);
        self
    }

    pub const fn error_name(mut self, class: &'static str) -> Self {
        self.error_name = class;
        self
    }
}

pub struct Source {
    pub name: &'static str,
    pub build: fn(&Value) -> Result<Vec<El>, String>,
}

pub struct Page {
    pub path: &'static str,
    pub title: String,
    pub main: fn() -> Vec<El>,
    pub data: Option<&'static str>,
    pub sources: &'static [Source],
    pub endpoints: &'static [Endpoint],
    pub uploads: &'static [upload::Upload],
}

#[derive(Deserialize)]
struct Runtime {
    html: String,
    files: HashMap<String, PathBuf>,
    #[serde(default)]
    templates: HashMap<String, String>,
}

struct Session {
    chat_files: Option<attachments::ChatFiles>,
    state: PageState,
    store: Option<Arc<Mutex<page_store::PageStore>>>,
    channel: Option<page_store::Attachment>,
    uploads: HashMap<String, upload::Transfer>,
    path: &'static str,
    owner: String,
    seen: Instant,
}

/// A page expires `PAGE_TTL` after its last use: opening it and the end of every call that names it
/// for its owner renew it. A page with a call in progress does not expire (GC-230 §010).
struct Host {
    runtime: Runtime,
    pages: HashMap<&'static str, Page>,
    stores: HashMap<&'static str, page_store::Factory>,
    sessions: Mutex<HashMap<String, Session>>,
    /// The number of calls in progress of each page. Lock it only while `sessions` is locked, or alone.
    page_calls: Mutex<HashMap<String, usize>>,
}

impl Host {
    /// True when the page of `session` has expired: its last use is `PAGE_TTL` ago or more and no call
    /// of the page is in progress (GC-230 §010).
    pub(crate) fn page_expired(&self, page_id: &str, session: &Session) -> bool {
        session.seen.elapsed() >= PAGE_TTL && !self.page_calls.lock().unwrap().contains_key(page_id)
    }
}

/// The `finally` block of `run` in the reference server. It runs when the call ends, also when the
/// call is dropped. It ends the call of the page and renews the page if the page is still open.
struct Finally<'a> {
    host: &'a Host,
    page_id: String,
}

impl Drop for Finally<'_> {
    fn drop(&mut self) {
        let mut sessions = self.host.sessions.lock().unwrap();
        let mut page_calls = self.host.page_calls.lock().unwrap();
        let calls = page_calls
            .remove(&self.page_id)
            .expect("a call in progress")
            - 1;
        if calls > 0 {
            page_calls.insert(self.page_id.clone(), calls);
        }
        if let Some(current) = sessions.get_mut(&self.page_id) {
            current.seen = Instant::now();
        }
    }
}

type Shared = State<Arc<Host>>;
const PAGE_TTL: Duration = Duration::from_secs(1800);

/// Mount the declared pages and the assets listed by prepare.mjs.
pub fn router(runtime: &Path, pages: Vec<Page>) -> std::io::Result<Router> {
    router_with_stores(
        runtime,
        pages.into_iter().map(|page| (page, None)).collect(),
    )
}

/// Mount pages with optional per-session PageStore factories.
pub fn router_with_stores(
    runtime: &Path,
    pages: Vec<(Page, Option<page_store::Factory>)>,
) -> std::io::Result<Router> {
    let mut stores = HashMap::new();
    let runtime = serde_json::from_slice(&std::fs::read(runtime)?)?;
    let mut routes = Router::new();
    let mut registry = HashMap::new();
    for (page, factory) in pages {
        if let Some(factory) = factory {
            stores.insert(page.path, factory);
        }
        let path = page.path;
        let page_route = get(move |state, headers| open_page(state, headers, path))
            .head(|| async { (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "GET")]) });
        let index = format!("{}/index.html", path.trim_end_matches('/'));
        routes = routes
            .route(path, page_route.clone())
            .route(&index, page_route);
        registry.insert(path, page);
    }
    let host = Host {
        runtime,
        stores,
        pages: registry,
        sessions: Mutex::default(),
        page_calls: Mutex::default(),
    };
    Ok(routes
        .route("/gramlot/rpc", post(rpc))
        .route("/gramlot/close", post(close))
        .route("/gramlot/store", get(page_store::upgrade))
        .route("/gramlot/upload", post(upload::receive))
        .route(
            "/gramlot/attachment/{page_id}/{id}",
            get(attachments::download),
        )
        .fallback(get(asset))
        .with_state(Arc::new(host)))
}

fn token<const N: usize>() -> String {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("OS randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn owner(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| {
            part.trim()
                .strip_prefix("gramlot_owner=")
                .filter(|value| !value.is_empty())
        })
}

async fn open_page(State(host): Shared, headers: HeaderMap, path: &'static str) -> Response {
    let store = if let Some(&factory) = host.stores.get(path) {
        match tokio::task::spawn_blocking(factory).await {
            Ok(store) => Some(Arc::new(Mutex::new(store))),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        None
    };
    let mut sessions = host.sessions.lock().unwrap();
    sessions.retain(|page_id, session| !host.page_expired(page_id, session));
    if sessions.len() >= 1000 {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let Ok(id) = genro_toolbox::get_uuid() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let cookie = owner(&headers);
    let owner = cookie.map(str::to_owned).unwrap_or_else(token::<24>);
    let mut response_headers = HeaderMap::new();
    response_headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if cookie.is_none() {
        response_headers.insert(
            header::SET_COOKIE,
            format!("gramlot_owner={owner}; Path=/; HttpOnly; SameSite=Lax")
                .parse()
                .unwrap(),
        );
    }
    let chat_files = store
        .as_ref()
        .and_then(|s| s.lock().unwrap().chat_files.clone());
    if let Some(files) = &chat_files {
        files.bind(&id);
    }
    sessions.insert(
        id.clone(),
        Session {
            chat_files,
            store,
            channel: None,
            state: PageState::default(),
            uploads: HashMap::new(),
            path,
            owner,
            seen: Instant::now(),
        },
    );
    let title = host.pages[path]
        .title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    (
        response_headers,
        Html(
            host.runtime
                .templates
                .get(path)
                .unwrap_or(&host.runtime.html)
                .replace("__GRAMLOT_PAGE_ID__", &id)
                .replace("__GRAMLOT_NONCE__", &token::<16>())
                .replace("__GRAMLOT_PAGE_TITLE__", &title),
        ),
    )
        .into_response()
}

// HTTP requests use the JSON transport of TYTX.
fn envelope(headers: &HeaderMap, bytes: &[u8]) -> Result<Value, StatusCode> {
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim();
    if !mime.eq_ignore_ascii_case("application/json") {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| StatusCode::BAD_REQUEST)?
        .trim_start_matches('\u{feff}');
    serde_json::from_str(text.strip_suffix("::JS").unwrap_or(text))
        .map_err(|_| StatusCode::BAD_REQUEST)
}

async fn rpc(
    State(host): Shared,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    let request = envelope(&headers, &body)?;
    dispatch(&host, &headers, request).await
}

async fn dispatch(
    host: &Host,
    headers: &HeaderMap,
    request: Value,
) -> Result<Json<Value>, StatusCode> {
    let field = |key: &str| request[key].as_str().ok_or(StatusCode::BAD_REQUEST);
    let kind = field("contentType")?;
    field("id")?;
    field("pageId")?;
    field("name")?;
    if !matches!(kind, "source" | "data" | "upload") || !request["params"].is_object() {
        return Err(StatusCode::BAD_REQUEST);
    }
    run(host, headers, &request).await
}

/// Run a checked request on a page of its owner that has not expired: the value of the response.
/// While the call is in progress the page does not expire. The end of the call renews the page,
/// whatever the outcome of the method; any other call renews nothing (GC-230 §010).
async fn run(host: &Host, headers: &HeaderMap, request: &Value) -> Result<Json<Value>, StatusCode> {
    let field = |key: &str| request[key].as_str().expect("checked by dispatch");
    let (id, page_id, kind, name) = (
        field("id"),
        field("pageId"),
        field("contentType"),
        field("name"),
    );
    let error = |code, class, message: String| {
        Json(json!({
            "id": id, "contentType": kind, "error": {"code": code, "name": class, "message": message}
        }))
    };
    let (path, state) = {
        let mut sessions = host.sessions.lock().unwrap();
        let full = if kind == "upload" && name == "prepare" {
            sessions.retain(|page_id, page| !host.page_expired(page_id, page));
            sessions
                .values_mut()
                .map(|page| {
                    page.uploads.retain(|_, transfer| !transfer.expired());
                    page.uploads.len()
                })
                .sum::<usize>()
                >= 1000
        } else {
            false
        };
        let Some(session) = sessions
            .get_mut(page_id)
            .filter(|s| Some(s.owner.as_str()) == owner(headers) && !host.page_expired(page_id, s))
        else {
            return Ok(error(
                "page_expired",
                "PageExpired",
                "Unknown or expired page".into(),
            ));
        };
        if kind == "upload" {
            // The upload control runs while `sessions` is locked: the call starts and ends here.
            if full {
                session.seen = Instant::now();
                return Ok(error(
                    "application_error",
                    "UploadError",
                    "Upload registry capacity reached".into(),
                ));
            }
            let result = upload::control(
                &host.pages[session.path],
                &session.state,
                session.chat_files.as_ref(),
                &mut session.uploads,
                name,
                &request["params"],
            );
            session.seen = Instant::now();
            return Ok(match result {
                Ok(value) => Json(json!({"id":id,"contentType":kind,"value":value})),
                Err(message) => error("application_error", "UploadError", message),
            });
        }
        *host
            .page_calls
            .lock()
            .unwrap()
            .entry(page_id.into())
            .or_default() += 1;
        (session.path, session.state.clone())
    };
    let _finally = Finally {
        host,
        page_id: page_id.into(),
    };
    run_call(&host.pages[path], state, request).await
}

/// Run the fragment or endpoint of the request on the page of `path`. `name` is `main`, a source
/// of the page or a data endpoint of the page.
async fn run_call(
    page: &Page,
    state: PageState,
    request: &Value,
) -> Result<Json<Value>, StatusCode> {
    let field = |key: &str| request[key].as_str().expect("checked by dispatch");
    let (id, kind, name) = (field("id"), field("contentType"), field("name"));
    let error = |code, class, message: String| {
        Json(json!({
            "id": id, "contentType": kind, "error": {"code": code, "name": class, "message": message}
        }))
    };
    if kind == "data" {
        let Some(endpoint) = page.endpoints.iter().find(|method| method.name == name) else {
            return Ok(error(
                "not_found",
                "EndpointNotFound",
                format!("Unknown endpoint {name}"),
            ));
        };
        if endpoint.auth.is_some() {
            return Ok(error(
                "not_authenticated",
                "NotAuthenticated",
                format!("Access refused: {name}"),
            ));
        }
        let call = endpoint.call;
        let params = request["params"].clone();
        let result = tokio::task::spawn_blocking(move || call(&state, &params))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(match result {
            Ok(value) => Json(json!({"id":id, "contentType":kind, "value":value.to_wire()})),
            Err(message) => error("application_error", endpoint.error_name, message),
        });
    }
    let nodes = if name == "main" {
        tokio::task::spawn_blocking(page.main)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else if let Some(source) = page.sources.iter().find(|source| source.name == name) {
        match (source.build)(&request["params"]) {
            Ok(nodes) => nodes,
            Err(message) => return Ok(error("application_error", "SourceError", message)),
        }
    } else {
        return Ok(error(
            "not_found",
            "SourceNotFound",
            format!("Unknown source {name}"),
        ));
    };
    let nodes = nodes.into_iter().filter_map(El::anonymous).collect();
    let mut reply =
        json!({"id": id, "contentType": kind, "sourceFormat": "xml", "value": recipe(nodes)});
    if let ("main", Some(data)) = (name, page.data) {
        reply["data"] = Value::from(data.trim());
    }
    Ok(Json(reply))
}

async fn close(
    State(host): Shared,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    let request = envelope(&headers, &body)?;
    let id = request["pageId"].as_str().ok_or(StatusCode::BAD_REQUEST)?;
    let mut sessions = host.sessions.lock().unwrap();
    if sessions
        .get(id)
        .is_some_and(|s| Some(s.owner.as_str()) == owner(&headers))
    {
        if let Some(a) = sessions.remove(id).and_then(|s| s.channel) {
            page_store::closed(&a, id);
        }
    }
    Ok(Json(json!({"ok": true})))
}

async fn asset(State(host): Shared, OriginalUri(uri): OriginalUri) -> Response {
    let Some(file) = host.runtime.files.get(uri.path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match file.extension().and_then(|ext| ext.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    match tokio::fs::read(file).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, mime)], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const PATH: &str = "/wait";
    const OWNER: &str = "owner-1";

    /// The channels of the `wait` endpoint: it tells the test that it started, then waits for the test.
    #[derive(Default)]
    struct Gate(Option<(tokio::sync::oneshot::Sender<()>, mpsc::Receiver<()>)>);

    fn wait(state: &PageState, _: &Value) -> Result<bag::DataValue, String> {
        let (started, release) = state.with(|gate: &mut Gate| gate.0.take()).expect("gate");
        started.send(()).unwrap();
        release.recv().unwrap();
        Ok(json!("done").into())
    }

    static ENDPOINTS: [Endpoint; 1] = [Endpoint::new("wait", wait)];

    fn host() -> Arc<Host> {
        let page = Page {
            path: PATH,
            title: "Wait".into(),
            main: Vec::new,
            data: None,
            sources: &[],
            endpoints: &ENDPOINTS,
            uploads: &[],
        };
        Arc::new(Host {
            runtime: Runtime {
                html: String::new(),
                files: HashMap::new(),
                templates: HashMap::new(),
            },
            pages: HashMap::from([(PATH, page)]),
            stores: HashMap::new(),
            sessions: Mutex::default(),
            page_calls: Mutex::default(),
        })
    }

    fn headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        let cookie = format!("gramlot_owner={OWNER}");
        headers.insert(header::COOKIE, cookie.parse().unwrap());
        headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        headers
    }

    /// Open a page and start a call of `wait` on it. Return the page id, the call and the
    /// sender that ends the call.
    async fn start_call(
        host: &Arc<Host>,
    ) -> (
        String,
        tokio::task::JoinHandle<Result<Json<Value>, StatusCode>>,
        mpsc::Sender<()>,
    ) {
        let page_id = "page-1".to_owned();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let state = PageState::default();
        state.with(|gate: &mut Gate| gate.0 = Some((started_tx, release_rx)));
        host.sessions.lock().unwrap().insert(
            page_id.clone(),
            Session {
                chat_files: None,
                state,
                store: None,
                channel: None,
                uploads: HashMap::new(),
                path: PATH,
                owner: OWNER.into(),
                seen: Instant::now(),
            },
        );
        let request = json!({"id": "1", "pageId": page_id, "contentType": "data", "name": "wait", "params": {}});
        let call = tokio::spawn({
            let host = host.clone();
            async move { dispatch(&host, &headers(), request).await }
        });
        started_rx.await.unwrap();
        (page_id, call, release_tx)
    }

    /// Move the last use of the page `PAGE_TTL` into the past.
    fn age(host: &Host, page_id: &str) {
        let mut sessions = host.sessions.lock().unwrap();
        let session = sessions.get_mut(page_id).unwrap();
        session.seen = Instant::now().checked_sub(PAGE_TTL).unwrap();
    }

    /// Opening a page removes the expired pages.
    async fn prune(host: &Arc<Host>) {
        open_page(State(host.clone()), headers(), PATH).await;
    }

    #[tokio::test]
    async fn a_call_longer_than_the_ttl_keeps_the_page() {
        let host = host();
        let (page_id, call, release) = start_call(&host).await;
        age(&host, &page_id);
        prune(&host).await;
        assert!(host.sessions.lock().unwrap().contains_key(&page_id));
        release.send(()).unwrap();
        let reply = call.await.unwrap().unwrap();
        assert_eq!(reply.0["value"], json!("done"));
        assert!(host.page_calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_page_expires_ttl_after_the_end_of_the_call() {
        let host = host();
        let (page_id, call, release) = start_call(&host).await;
        let before_end = Instant::now();
        release.send(()).unwrap();
        let reply = call.await.unwrap().unwrap();
        assert_eq!(reply.0["value"], json!("done"));
        let seen = host.sessions.lock().unwrap()[&page_id].seen;
        assert!(seen >= before_end);
        prune(&host).await;
        assert!(host.sessions.lock().unwrap().contains_key(&page_id));
        age(&host, &page_id);
        prune(&host).await;
        assert!(!host.sessions.lock().unwrap().contains_key(&page_id));
    }

    #[tokio::test]
    async fn a_close_during_a_call_closes_the_page() {
        let host = host();
        let (page_id, call, release) = start_call(&host).await;
        let body = Bytes::from(json!({"pageId": page_id}).to_string());
        let closed = close(State(host.clone()), headers(), body).await.unwrap();
        assert_eq!(closed.0, json!({"ok": true}));
        assert!(!host.sessions.lock().unwrap().contains_key(&page_id));
        release.send(()).unwrap();
        let reply = call.await.unwrap().unwrap();
        assert_eq!(reply.0["value"], json!("done"));
        assert!(!host.sessions.lock().unwrap().contains_key(&page_id));
        assert!(host.page_calls.lock().unwrap().is_empty());
    }
}
