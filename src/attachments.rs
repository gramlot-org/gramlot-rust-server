//! Private files owned by a chat page. The store and the HTTP host share the same handles.
use crate::{owner, token, Shared};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Write,
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;
use tokio_util::io::ReaderStream;

#[derive(Default, Clone)]
pub struct ChatFiles(Arc<Mutex<Directory>>);
#[derive(Default)]
struct Directory {
    page_id: String,
    files: HashMap<String, Attachment>,
}

#[derive(Clone)]
pub struct Attachment {
    pub name: String,
    pub media: String,
    pub url: String,
    pub size: usize,
    file: Arc<NamedTempFile>,
}

impl Attachment {
    pub fn read(&self) -> Result<Vec<u8>, String> {
        std::fs::read(self.file.path()).map_err(|e| e.to_string())
    }
}

impl ChatFiles {
    pub(crate) fn bind(&self, page_id: &str) {
        self.0.lock().unwrap().page_id = page_id.to_owned();
    }
    pub fn get(&self, id: &str) -> Result<Attachment, String> {
        self.0
            .lock()
            .unwrap()
            .files
            .get(id)
            .cloned()
            .ok_or_else(|| "Unknown chat attachment".into())
    }
    pub(crate) fn save(&self, file: NamedTempFile, name: &str, media: &str, size: usize) -> Value {
        let id = token::<24>();
        let mut directory = self.0.lock().unwrap();
        let url = format!("/gramlot/attachment/{}/{id}", directory.page_id);
        let mut reference = json!({"ref":id,"name":name,"mediaType":media,"size":size});
        if media.starts_with("image/") {
            reference["url"] = json!(url);
        }
        directory.files.insert(
            id,
            Attachment {
                name: name.into(),
                media: media.into(),
                url,
                size,
                file: Arc::new(file),
            },
        );
        reference
    }
    pub fn image_url(&self, png: &[u8]) -> Result<String, String> {
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Invalid PNG".into());
        }
        let mut file = NamedTempFile::new().map_err(|e| e.to_string())?;
        file.write_all(png).map_err(|e| e.to_string())?;
        Ok(self.save(file, "image.png", "image/png", png.len())["url"]
            .as_str()
            .unwrap()
            .to_string())
    }
}

pub(crate) fn check_type(name: &str, media: &str, size: usize) -> Result<(), String> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let expected = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "md" | "csv" | "json" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "css"
        | "sql" | "yaml" | "yml" | "xml" | "sh" | "toml" | "log" => "text/plain",
        _ => return Err("Unsupported attachment type".into()),
    };
    if size == 0 || media != expected || name.chars().count() > 255 || name.contains(['/', '\\']) {
        return Err("Invalid attachment".into());
    }
    Ok(())
}

/// Validate text one block at a time, carrying an incomplete UTF-8 code point.
pub(crate) fn validate_block(
    media: &str,
    offset: usize,
    bytes: &[u8],
    carry: &mut Vec<u8>,
    last: bool,
) -> bool {
    if media == "text/plain" {
        carry.extend_from_slice(bytes);
        if carry.contains(&0) {
            return false;
        }
        match std::str::from_utf8(carry) {
            Ok(_) => carry.clear(),
            Err(e) if !last && e.error_len().is_none() => {
                carry.drain(..e.valid_up_to());
            }
            Err(_) => return false,
        }
        return true;
    }
    offset != 0
        || match media {
            "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => bytes.starts_with(&[255, 216, 255]),
            "application/pdf" => bytes.starts_with(b"%PDF-"),
            "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            _ => false,
        }
}

pub(crate) async fn download(
    State(host): Shared,
    Path((page_id, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let attachment = {
        let sessions = host.sessions.lock().unwrap();
        let session = sessions
            .get(&page_id)
            .filter(|s| {
                Some(s.owner.as_str()) == owner(&headers) && !host.page_expired(&page_id, s)
            })
            .ok_or(StatusCode::NOT_FOUND)?;
        session
            .chat_files
            .as_ref()
            .ok_or(StatusCode::NOT_FOUND)?
            .get(&id)
            .map_err(|_| StatusCode::NOT_FOUND)?
    };
    if !attachment.media.starts_with("image/") {
        return Err(StatusCode::NOT_FOUND);
    }
    let file = tokio::fs::File::open(attachment.file.path())
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok((
        [
            (header::CONTENT_TYPE, attachment.media.as_str()),
            (header::CACHE_CONTROL, "private, no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            ),
        ],
        Body::from_stream(ReaderStream::with_capacity(file, 256 * 1024)),
    )
        .into_response())
}
