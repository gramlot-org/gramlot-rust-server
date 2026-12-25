//! Local HTTP adapter for Gramlot pages authored in Rust.
#[cfg(feature = "tree")]
pub mod asqueel_relations;
pub mod attachments;
pub mod bag;
pub mod document_store;
pub mod documents;
mod localization;
#[cfg(feature = "tree")]
pub mod multi_frame;
pub mod page_store;
pub mod recipe;
pub mod source;
#[cfg(feature = "tree")]
pub mod tree_store;
pub mod upload;
#[cfg(feature = "asqueel")]
pub mod virtual_selection;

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
use recipe::El;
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

/// The module name of the page file `path`, as Python `page_module_name` and JS `pageModuleName`
/// (Gramlot core 32bf7631): `gramlot_page_` and the first 16 hex characters of the SHA-256 of the
/// real absolute path without its extension (UTF-8, `/` separators). The Python, JavaScript and Rust
/// files of one page give the same name, so the `resolver_module` of their resolvers is the same.
pub fn page_module_name(path: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let real = std::fs::canonicalize(path)?;
    let stem = real.with_extension("");
    let stem = stem
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let digest = Sha256::digest(stem.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("gramlot_page_{}", &hex[..16]))
}

pub struct Source {
    pub name: &'static str,
    pub build: fn(&Value) -> Result<Vec<El>, String>,
}

/// A named Source transformation declared by the page. The first selected wrapper
/// encloses the other wrappers and the result of main.
pub struct Wrapper {
    pub name: &'static str,
    pub build: fn(Vec<El>) -> Vec<El>,
}

pub struct Page {
    pub path: &'static str,
    pub title: String,
    pub main: fn() -> Vec<El>,
    /// The Data of the lesson file `<page>_data.tytx`. The server does not send it: the answer of
    /// `main` carries the Source block only, as the Python and JavaScript servers (GC-101-320).
    pub data: Option<&'static str>,
    pub sources: &'static [Source],
    pub endpoints: &'static [Endpoint],
    pub uploads: &'static [upload::Upload],
}

#[derive(Deserialize)]
struct Runtime {
    #[serde(rename = "sourceLanguage")]
    source_language: Option<String>,
    translations: Option<HashMap<String, HashMap<String, String>>>,
    #[serde(default)]
    forms: localization::Forms,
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
    pages: HashMap<&'static str, (Page, &'static [Wrapper])>,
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
    router_with_wrappers(
        runtime,
        pages
            .into_iter()
            .map(|(page, store)| (page, store, &[][..]))
            .collect(),
    )
}

/// Mount pages with their own stores and allowed main Source wrappers.
pub fn router_with_wrappers(
    runtime: &Path,
    pages: Vec<(Page, Option<page_store::Factory>, &'static [Wrapper])>,
) -> std::io::Result<Router> {
    let mut stores = HashMap::new();
    let runtime = serde_json::from_slice(&std::fs::read(runtime)?)?;
    let mut routes = Router::new();
    let mut registry = HashMap::new();
    for (page, factory, wrappers) in pages {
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
        registry.insert(path, (page, wrappers));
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
        .0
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

async fn rpc(State(host): Shared, headers: HeaderMap, body: Bytes) -> Result<Response, StatusCode> {
    let request = envelope(&headers, &body)?;
    dispatch(&host, &headers, request).await.map(jsonl_response)
}

async fn dispatch(host: &Host, headers: &HeaderMap, request: Value) -> Result<String, StatusCode> {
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
async fn run(host: &Host, headers: &HeaderMap, request: &Value) -> Result<String, StatusCode> {
    let field = |key: &str| request[key].as_str().expect("checked by dispatch");
    let (id, page_id, kind, name) = (
        field("id"),
        field("pageId"),
        field("contentType"),
        field("name"),
    );
    let error =
        |code: &str, class: &str, message: String| answer(id, kind, Err((code, class, message)));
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
                &host.pages[session.path].0,
                &session.state,
                session.chat_files.as_ref(),
                &mut session.uploads,
                name,
                &request["params"],
            );
            session.seen = Instant::now();
            return Ok(match result {
                Ok(value) => answer(id, kind, Ok(genro_bag::Value::from(value))),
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
    let (page, wrappers) = &host.pages[path];
    let translations = match &host.runtime.translations {
        Some(catalogs)
            if request["contentType"] == "source" || request["contentType"] == "data" =>
        {
            let source_language = host
                .runtime
                .source_language
                .as_deref()
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            let code = match request.get("language") {
                None => source_language,
                Some(Value::String(code)) => code.as_str(),
                _ => return Err(StatusCode::BAD_REQUEST),
            };
            Some(localization::Request {
                table: (
                    source_language,
                    catalogs.get(code).ok_or(StatusCode::BAD_REQUEST)?,
                ),
                language: code,
                forms: &host.runtime.forms,
            })
        }
        _ => None,
    };
    run_call(page, wrappers, state, request, translations).await
}

/// Validate the whole selection before invoking the page or any wrapper.
fn select_wrappers<'a>(
    available: &'a [Wrapper],
    selection: &Value,
) -> Result<Vec<&'a Wrapper>, String> {
    let invalid = || "Invalid wrapper selection".to_owned();
    let names = selection.as_str().ok_or_else(invalid)?;
    if !names.split(',').all(|name| {
        name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    }) {
        return Err(invalid());
    }
    names
        .split(',')
        .map(|name| {
            available
                .iter()
                .find(|wrapper| wrapper.name == name)
                .ok_or_else(|| format!("Unknown wrapper: {name}"))
        })
        .collect()
}

/// Run the fragment or endpoint of the request on the page of `path`. `name` is `main`, a source
/// of the page or a data endpoint of the page.
async fn run_call(
    page: &Page,
    wrappers: &'static [Wrapper],
    state: PageState,
    request: &Value,
    localization: Option<localization::Request<'_>>,
) -> Result<String, StatusCode> {
    let translations = localization.map(|request| request.table);
    let field = |key: &str| request[key].as_str().expect("checked by dispatch");
    let (id, kind, name) = (field("id"), field("contentType"), field("name"));
    let error =
        |code: &str, class: &str, message: String| answer(id, kind, Err((code, class, message)));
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
            Ok(value) => match value.project(localization) {
                Ok(value) => answer(id, kind, Ok(value)),
                Err(message) => error("application_error", "SerializationError", message),
            },
            Err(message) => error("application_error", endpoint.error_name, message),
        });
    }
    let nodes = if name == "main" {
        let selected = match request["params"].get("wrapper") {
            Some(value) => match select_wrappers(wrappers, value) {
                Ok(selected) => selected,
                Err(message) => return Ok(error("not_found", "SourceNotFound", message)),
            },
            None => Vec::new(),
        };
        let main = page.main;
        tokio::task::spawn_blocking(move || {
            selected
                .into_iter()
                .rev()
                .fold(main(), |nodes, wrapper| (wrapper.build)(nodes))
        })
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
    Ok(match recipe::localized_source(nodes, translations) {
        Ok(source) => answer(id, kind, Ok(genro_bag::Value::Bag(source))),
        Err(message) => error("application_error", "SourceError", message),
    })
}

/// Python `GramlotServer.call`: the RPC answer of a request, a JSONL document (GC-230 §020): the
/// envelope line, then the Bag block of the value. A value that TYTX cannot serialise is an
/// error outcome in the answer.
pub(crate) fn answer(
    id: &str,
    kind: &str,
    outcome: Result<genro_bag::Value, (&str, &str, String)>,
) -> String {
    let mut response = genro_bag::Attrs::new();
    response.insert("id".into(), id.into());
    response.insert("contentType".into(), kind.into());
    let failure = |code: &str, name: &str, message: String| {
        genro_bag::Value::Object(genro_bag::Attrs::from([
            ("code".to_owned(), code.into()),
            ("name".to_owned(), name.into()),
            ("message".to_owned(), message.into()),
        ]))
    };
    let mut blocks = Vec::new();
    match outcome {
        Ok(value) if documents::is_block_value(&value) => {
            let genro_bag::Value::Bag(bag) = value else {
                unreachable!("a block value is a Bag")
            };
            blocks.push(bag);
        }
        Ok(value) => {
            response.insert("value".into(), value);
        }
        Err((code, name, message)) => {
            response.insert("error".into(), failure(code, name, message));
        }
    }
    documents::write_answer(bag::registry(), response.clone(), &blocks).unwrap_or_else(|message| {
        response.shift_remove("value");
        response.insert(
            "error".into(),
            failure("application_error", "SerializationError", message),
        );
        documents::write_answer(bag::registry(), response, &[]).expect("an error answer serialises")
    })
}

/// The HTTP response of an RPC answer: `application/jsonl` with `X-TYTX-Transport: jsonl`.
fn jsonl_response(text: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/jsonl"),
            (header::HeaderName::from_static("x-tytx-transport"), "jsonl"),
        ],
        text,
    )
        .into_response()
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
    /// The answer of the `wait` endpoint (GC-230 §020).
    const DONE: &str = "{\"__envelope\":{\"id\":\"1\",\"contentType\":\"data\",\"value\":\"done\",\"__blocks\":0}}\n";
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

    #[tokio::test]
    async fn localized_endpoint_keeps_code_and_arguments_out_of_the_template_lookup() {
        fn summary(_: &PageState, params: &Value) -> Result<bag::DataValue, String> {
            Ok(bag::DataValue::localizer("{#} file::[en]", params.clone()))
        }
        static METHODS: [Endpoint; 2] = [
            Endpoint::new("summary", summary),
            Endpoint::new("private", summary).auth("admin"),
        ];
        let page = Page {
            path: PATH,
            title: "Summary".into(),
            main: Vec::new(),
            data: None,
            sources: &[],
            endpoints: &METHODS,
            uploads: &[],
        };
        let labels = HashMap::new();
        let forms = HashMap::from([(
            "{#} file::[en]".into(),
            HashMap::from([("pl_few".into(), "{#} pliki".into())]),
        )]);
        let language = Some(localization::Request {
            table: ("en", &labels),
            language: "pl",
            forms: &forms,
        });
        let mut req = json!({"id":"1","name":"summary","contentType":"data","params":{"count":2}});
        let wire = run_call(&page, &[], PageState::default(), &req, language)
            .await
            .unwrap();
        assert_eq!(wire, answer("1", "data", Ok("2 pliki".into())));
        req["name"] = json!("private");
        req["params"] = json!({});
        let denied = run_call(&page, &[], PageState::default(), &req, language)
            .await
            .unwrap();
        assert!(denied.contains("not_authenticated"));
    }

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
                source_language: None,
                translations: None,
                forms: Default::default(),
                html: String::new(),
                files: HashMap::new(),
                templates: HashMap::new(),
            },
            pages: HashMap::from([(PATH, (page, &[][..]))]),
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
        tokio::task::JoinHandle<Result<String, StatusCode>>,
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
        assert_eq!(reply, DONE);
        assert!(host.page_calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_page_expires_ttl_after_the_end_of_the_call() {
        let host = host();
        let (page_id, call, release) = start_call(&host).await;
        let before_end = Instant::now();
        release.send(()).unwrap();
        let reply = call.await.unwrap().unwrap();
        assert_eq!(reply, DONE);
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
        assert_eq!(reply, DONE);
        assert!(!host.sessions.lock().unwrap().contains_key(&page_id));
        assert!(host.page_calls.lock().unwrap().is_empty());
    }

    // The expected texts are the answers that the Python `write_answer` writes for the same values.
    #[test]
    fn a_bag_value_is_the_block_of_the_answer() {
        let mut bag = genro_bag::Bag::new();
        bag.set_item("a", 1_i64).unwrap();
        let price = genro_bag::genro_tytx::Value::Decimal("1.50".parse().unwrap());
        bag.set_item("p", genro_bag::Value::from(price)).unwrap();
        assert_eq!(
            answer("1", "data", Ok(genro_bag::Value::Bag(bag))),
            "{\"__envelope\":{\"id\":\"1\",\"contentType\":\"data\",\"__blocks\":1}}\n{\"__cls\":\"Bag\"}\n\
             [[],\"a\",null,1,{}]\n[[],\"p\",null,\"1.50::N\",{}]\n{\"__totalrows\":2}\n"
        );
    }

    #[test]
    fn another_value_is_the_value_of_the_envelope() {
        let value = genro_bag::Value::from(json!({"t": "x::L", "n": null}));
        assert_eq!(
            answer("1", "data", Ok(value)),
            "{\"__envelope\":{\"id\":\"1\",\"contentType\":\"data\",\"value\":{\"t\":\"x::L\",\"n\":null},\"__blocks\":0}}\n"
        );
    }

    #[tokio::test]
    async fn main_uses_only_the_selected_page_wrappers_in_order() {
        use recipe::el;
        static WRAPPERS: [Wrapper; 2] = [
            Wrapper {
                name: "outer",
                build: |nodes| vec![el("div").cs(nodes)],
            },
            Wrapper {
                name: "inner2",
                build: |nodes| vec![el("section").cs(nodes)],
            },
        ];
        let host = host();
        let page = &host.pages[PATH].0;
        let mut request = json!({"id":"1","name":"main","contentType":"source","params":{}});
        let plain = run_call(page, &WRAPPERS, PageState::default(), &request, None)
            .await
            .unwrap();
        assert_eq!(
            plain,
            answer(
                "1",
                "source",
                Ok(genro_bag::Value::Bag(recipe::source(vec![]).unwrap()))
            )
        );
        request["params"]["wrapper"] = json!("outer,inner2");
        let wrapped = run_call(page, &WRAPPERS, PageState::default(), &request, None)
            .await
            .unwrap();
        let expected = recipe::source(vec![el("div").c(el("section"))]).unwrap();
        assert_eq!(
            wrapped,
            answer("1", "source", Ok(genro_bag::Value::Bag(expected)))
        );
        for invalid in [
            json!(""),
            json!("inner2,"),
            json!("Outer"),
            json!("outer, missing"),
            json!(null),
            json!(1),
        ] {
            request["params"]["wrapper"] = invalid;
            let response = run_call(page, &WRAPPERS, PageState::default(), &request, None)
                .await
                .unwrap();
            assert!(response.contains("Invalid wrapper selection"));
        }
        request["params"]["wrapper"] = json!("outer,unknown");
        let response = run_call(page, &WRAPPERS, PageState::default(), &request, None)
            .await
            .unwrap();
        assert!(response.contains("Unknown wrapper: unknown"));
        assert!(response.contains("SourceNotFound"));
        request["params"]["wrapper"] = json!("outer");
        let response = run_call(page, &[], PageState::default(), &request, None)
            .await
            .unwrap();
        assert!(response.contains("Unknown wrapper: outer"));
    }

    #[test]
    fn an_error_answer_has_no_block() {
        let error = Err(("not_found", "SourceNotFound", "Unknown source x".to_owned()));
        assert_eq!(
            answer("1", "source", error),
            "{\"__envelope\":{\"id\":\"1\",\"contentType\":\"source\",\"error\":{\"code\":\"not_found\",\
             \"name\":\"SourceNotFound\",\"message\":\"Unknown source x\"},\"__blocks\":0}}\n"
        );
    }

    /// The answers of the shared fixtures of the Gramlot core (`tests/fixtures/jsonl`).
    #[test]
    fn the_answers_match_the_shared_fixtures() {
        let date = genro_bag::genro_tytx::Value::Date("2026-01-15".parse().unwrap());
        let decimal = genro_bag::genro_tytx::Value::Decimal("12.50".parse().unwrap());
        let mut bag = genro_bag::Bag::new();
        bag.set_item("a", 1_i64).unwrap();
        let composite = genro_bag::Value::Object(genro_bag::Attrs::from([
            ("a".to_owned(), genro_bag::Value::from(1_i64)),
            ("d".to_owned(), genro_bag::Value::from(date)),
        ]));
        let cases = [
            (
                answer("1", "data", Ok(genro_bag::Value::from(decimal))),
                include_str!("../tests/fixtures/jsonl/scalar.jsonl"),
            ),
            (
                answer("2", "data", Ok(composite)),
                include_str!("../tests/fixtures/jsonl/composite.jsonl"),
            ),
            (
                answer("3", "data", Ok(genro_bag::Value::Bag(bag))),
                include_str!("../tests/fixtures/jsonl/bag.jsonl"),
            ),
            (
                answer(
                    "4",
                    "data",
                    Err(("application_error", "ValueError", "x".to_owned())),
                ),
                include_str!("../tests/fixtures/jsonl/error.jsonl"),
            ),
        ];
        for (written, fixture) in cases {
            assert_eq!(written, fixture);
        }
    }

    /// The Source block of `main.jsonl`: mixed text becomes `_text` of the parent.
    #[test]
    #[cfg(feature = "tree")]
    fn the_main_source_matches_the_shared_fixture() {
        use recipe::Pane;
        let mut page = Vec::new();
        let mut panel = page.div(kw! {id: "panel"});
        panel.set_text("homer");
        panel.span(kw! {id: "child"}).set_text("bart");
        let source = recipe::source(page).unwrap();
        let fixture = include_str!("../tests/fixtures/jsonl/main.jsonl");
        let block: String = fixture
            .lines()
            .skip(1)
            .take(4)
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(source::write_source(&source).unwrap(), block);
        let envelope = fixture
            .lines()
            .next()
            .unwrap()
            .replace("\"__blocks\":2", "\"__blocks\":1");
        assert_eq!(
            answer("5", "source", Ok(genro_bag::Value::Bag(source))),
            format!("{envelope}\n{block}")
        );
    }

    /// The files of one page give one module name; another folder gives another name.
    #[test]
    fn the_files_of_one_page_give_one_module_name() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        for name in ["page.py", "page.js", "page.rs"] {
            std::fs::write(folder.path().join(name), "").unwrap();
        }
        std::fs::write(other.path().join("page.rs"), "").unwrap();
        let name = |path: std::path::PathBuf| page_module_name(&path).unwrap();
        let python = name(folder.path().join("page.py"));
        assert_eq!(python.len(), "gramlot_page_".len() + 16);
        assert_eq!(name(folder.path().join("page.js")), python);
        assert_eq!(name(folder.path().join("page.rs")), python);
        assert_ne!(name(other.path().join("page.rs")), python);
    }
}
