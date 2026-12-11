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

struct Host {
    runtime: Runtime,
    pages: HashMap<&'static str, Page>,
    stores: HashMap<&'static str, page_store::Factory>,
    sessions: Mutex<HashMap<String, Session>>,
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
    sessions.retain(|_, session| session.seen.elapsed() < PAGE_TTL);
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
    let (id, page_id, kind, name) = (
        field("id")?,
        field("pageId")?,
        field("contentType")?,
        field("name")?,
    );
    if !matches!(kind, "source" | "data" | "upload") || !request["params"].is_object() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let error = |code, class, message: String| {
        Json(json!({
            "id": id, "contentType": kind, "error": {"code": code, "name": class, "message": message}
        }))
    };
    let (path, state) = {
        let mut sessions = host.sessions.lock().unwrap();
        let full = if kind == "upload" && name == "prepare" {
            sessions.retain(|_, page| page.seen.elapsed() < PAGE_TTL);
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
            .filter(|s| Some(s.owner.as_str()) == owner(&headers) && s.seen.elapsed() < PAGE_TTL)
        else {
            return Ok(error(
                "page_expired",
                "PageExpired",
                "Unknown or expired page".into(),
            ));
        };
        session.seen = Instant::now();
        if kind == "upload" {
            if full {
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
            return Ok(match result {
                Ok(value) => Json(json!({"id":id,"contentType":kind,"value":value})),
                Err(message) => error("application_error", "UploadError", message),
            });
        }
        (session.path, session.state.clone())
    };
    let page = &host.pages[path];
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
