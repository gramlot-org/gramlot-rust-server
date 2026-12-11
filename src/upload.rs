//! Page-owned, resumable upload grants for the HTTP adapter.
use crate::attachments::{self, ChatFiles};
use crate::{bag::wire_json, owner, token, Host, Page, PageState, Shared, PAGE_TTL};
use axum::{
    body::Body,
    http::{header, HeaderMap, StatusCode},
    Json,
};
use http_body_util::BodyExt;
use std::io::Write;
use tempfile::NamedTempFile;
const BLOCK_SIZE: usize = 256 * 1024;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Metadata {
    pub name: String,
    pub media_type: String,
    pub size: usize,
    pub fields: Map<String, Value>,
    pub context: Map<String, Value>,
}

/// The host counts bytes while streaming and calls finish only on an exact-length body.
pub struct Upload {
    pub name: &'static str,
    pub max_bytes: usize,
    pub prepare: fn(&PageState, &Metadata) -> Result<(), String>,
    pub finish: fn(&PageState, &Metadata, Vec<u8>) -> Result<Value, String>,
}

/// The standard VisualEditor upload target. Preserve the validated original TYTX.
pub const SOURCE_IMPORT: Upload = Upload {
    name: "import_source",
    max_bytes: 5 * 1024 * 1024,
    prepare: |_, metadata| {
        if metadata.name.to_ascii_lowercase().ends_with(".grmlt") {
            Ok(())
        } else {
            Err("Expected a .grmlt file".into())
        }
    },
    finish: |_, _, bytes| {
        let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        let source = crate::bag::read_bag(&text)?;
        if !matches!(
            source.wire_class().name(),
            "SourceBag" | "GramlotBuilderBag"
        ) || !source.keys().eq(["pageRoot"])
        {
            return Err("Expected one pageRoot Source".into());
        }
        Ok(Value::String(text))
    },
};

pub(crate) struct Transfer {
    operation: Operation,
    metadata: Metadata,
    grant: Option<String>,
    seen: Instant,
    partial: Option<NamedTempFile>,
    offset: usize,
    utf8: Vec<u8>,
    outcome: Value,
}
enum Operation {
    Application(&'static Upload),
    Chat(ChatFiles),
}
type Transfers = HashMap<String, Transfer>;
const GRANT_TTL: Duration = Duration::from_secs(300);

impl Transfer {
    fn abort(&mut self) {
        if self.outcome["state"] == "pending" {
            self.outcome = json!({"state":"unsaved"});
            self.grant = None;
            self.partial = None;
        }
    }
    pub(crate) fn expired(&self) -> bool {
        self.seen.elapsed()
            >= if self.offset == 0 && self.grant.is_some() {
                GRANT_TTL
            } else {
                PAGE_TTL
            }
    }
}

pub(crate) fn control(
    page: &Page,
    state: &PageState,
    chat_files: Option<&ChatFiles>,
    transfers: &mut Transfers,
    name: &str,
    params: &Value,
) -> Result<Value, String> {
    transfers.retain(|_, t| !t.expired());
    let params = params.as_object().ok_or("Invalid upload control")?;
    if name == "prepare" {
        if params.len() != 2 {
            return Err("Expected operation and metadata".into());
        }
        let name = params
            .get("operation")
            .and_then(Value::as_str)
            .ok_or("Expected upload operation")?;
        let metadata: Metadata =
            serde_json::from_value(params.get("metadata").ok_or("Expected metadata")?.clone())
                .map_err(|e| e.to_string())?;
        let operation = if name == "chat_files.receive" {
            let files = chat_files.ok_or("This page has no chat file store")?;
            attachments::check_type(&metadata.name, &metadata.media_type, metadata.size)?;
            Operation::Chat(files.clone())
        } else {
            let op = page
                .uploads
                .iter()
                .find(|u| u.name == name)
                .ok_or("Unknown upload operation")?;
            if metadata.size > op.max_bytes {
                return Err("Upload exceeds the target size limit".into());
            }
            (op.prepare)(state, &metadata)?;
            Operation::Application(op)
        };
        let id = token::<24>();
        let authorization = token::<32>();
        transfers.insert(
            id.clone(),
            Transfer {
                operation,
                metadata,
                grant: Some(authorization.clone()),
                seen: Instant::now(),
                partial: Some(NamedTempFile::new().map_err(|e| e.to_string())?),
                offset: 0,
                utf8: Vec::new(),
                outcome: json!({"state":"pending"}),
            },
        );
        return Ok(json!({"transferId":id,"authorization":authorization}));
    }
    if params.len() != 1 {
        return Err("Expected transferId".into());
    }
    let id = params
        .get("transferId")
        .and_then(Value::as_str)
        .ok_or("Expected transferId")?;
    let t = transfers
        .get_mut(id)
        .ok_or("Unknown or unauthorized upload")?;
    match name {
        "cancel" => t.abort(),
        "status" => {}
        _ => return Err("Unknown upload control".into()),
    }
    if t.outcome["state"] == "pending" {
        return Ok(json!({"state":"pending", "offset":t.offset}));
    }
    Ok(t.outcome.clone())
}

// Each operation rechecks membership so a close or cancellation takes effect during streaming.
struct Receipt {
    host: Arc<Host>,
    page_id: String,
    owner: String,
    id: String,
}
impl Receipt {
    fn with<T>(
        &self,
        f: impl FnOnce(&mut Transfer, &PageState) -> Result<T, StatusCode>,
    ) -> Result<T, StatusCode> {
        let mut sessions = self.host.sessions.lock().unwrap();
        let session = sessions
            .get_mut(&self.page_id)
            .filter(|p| p.owner == self.owner && !self.host.page_expired(&self.page_id, p))
            .ok_or(StatusCode::FORBIDDEN)?;
        let t = session
            .uploads
            .get_mut(&self.id)
            .filter(|t| !t.expired())
            .ok_or(StatusCode::FORBIDDEN)?;
        session.seen = Instant::now();
        t.seen = session.seen;
        f(t, &session.state)
    }
}
pub(crate) async fn receive(
    axum::extract::State(host): Shared,
    headers: HeaderMap,
    mut body: Body,
) -> Result<Json<Value>, StatusCode> {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .ok_or(StatusCode::FORBIDDEN)
    };
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_none_or(|s| !s.trim().eq_ignore_ascii_case("application/octet-stream"))
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let receipt = Receipt {
        host,
        page_id: get("x-gramlot-page-id")?.into(),
        id: get("x-gramlot-transfer-id")?.into(),
        owner: owner(&headers).ok_or(StatusCode::FORBIDDEN)?.into(),
    };
    let grant = get("x-gramlot-upload-token")?;
    let offset: usize = get("x-gramlot-upload-offset")?
        .parse()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let authorize = |t: &Transfer| {
        if t.grant.as_deref() != Some(grant) {
            return Err(StatusCode::FORBIDDEN);
        }
        if t.offset != offset || t.outcome["state"] != "pending" {
            return Err(StatusCode::CONFLICT);
        }
        Ok(())
    };
    let expected = receipt.with(|t, _| {
        authorize(t)?;
        Ok((t.metadata.size - offset).min(BLOCK_SIZE))
    })?;
    let mut block = Vec::with_capacity(expected);
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| StatusCode::BAD_REQUEST)?;
        if let Some(bytes) = frame.data_ref() {
            if bytes.len() > expected - block.len() {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            block.extend_from_slice(bytes);
        }
    }
    if block.len() != expected {
        return Err(StatusCode::BAD_REQUEST);
    }
    let outcome = receipt.with(|t, state| {
        authorize(t)?;
        let end = offset + block.len();
        if matches!(t.operation, Operation::Chat(_))
            && !attachments::validate_block(
                &t.metadata.media_type,
                offset,
                &block,
                &mut t.utf8,
                end == t.metadata.size,
            )
        {
            t.abort();
            return Err(StatusCode::UNPROCESSABLE_ENTITY);
        }
        if t.partial.as_mut().unwrap().write_all(&block).is_err() {
            t.abort();
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        t.offset = end;
        if end != t.metadata.size {
            return Ok(json!({"state":"pending","offset":end}));
        }
        let file = t.partial.take().unwrap();
        let result = match &t.operation {
            Operation::Chat(files) => Ok(files.save(
                file,
                &t.metadata.name,
                &t.metadata.media_type,
                t.metadata.size,
            )),
            Operation::Application(op) => std::fs::read(file.path())
                .map_err(|e| e.to_string())
                .and_then(|bytes| (op.finish)(state, &t.metadata, bytes)),
        };
        match result {
            Ok(result) => {
                t.grant = None;
                t.outcome = json!({"state":"completed","result":wire_json(&result)});
                Ok(t.outcome.clone())
            }
            Err(_) => {
                t.abort();
                Err(StatusCode::UNPROCESSABLE_ENTITY)
            }
        }
    })?;
    Ok(Json(outcome))
}
