//! Uploads (docs/PROTOCOL.md): `POST /api/upload` streams the body into the
//! upload folder, `GET /uploads/*` serves it back.

use super::*;
use axum::{
    body::{Body, HttpBody},
    extract::{Path as UrlPath, Request},
};
use std::{future::poll_fn, pin::Pin};
use tokio::io::AsyncWriteExt;
use tower_http::services::ServeFile;

/// The largest upload, in bytes.
pub(crate) const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

const CONTENT_SECURITY_POLICY: &str =
    "default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'";

/// What the answer calls a file whose name came out empty.
const UNNAMED: &str = "dosya";

/// The content type of an extension (without its dot, lowercase).
fn content_type(extension: &str) -> &'static str {
    match extension {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" => "text/plain; charset=utf-8",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// The extensions a browser may show inside the page; every other file is
/// sent as an attachment.
fn is_inline(extension: &str) -> bool {
    matches!(
        extension,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "mp4" | "webm" | "mp3" | "ogg" | "wav"
    )
}

/// `%XX` escapes decoded to bytes (a stray `%` stays as it is), the result
/// read as UTF-8.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[at + 1]), hex(bytes[at + 2])) {
                out.push((high * 16 + low) as u8);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name the client sent, decoded and reduced to its last path segment
/// and 120 clean characters.
fn display_name(header: Option<&HeaderValue>) -> String {
    let sent = header
        .and_then(|value| value.to_str().ok())
        .map(percent_decode)
        .unwrap_or_default();
    let base = sent.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = text::clean(base, 120);
    if name.is_empty() {
        UNNAMED.to_owned()
    } else {
        name
    }
}

/// The extension a stored file keeps: the part of `name` after its last
/// dot when it is 1-8 characters of `a-z0-9` once lowercased.
fn safe_extension(name: &str) -> Option<String> {
    let (_, extension) = name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    ((1..=8).contains(&extension.len())
        && extension
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
    .then_some(extension)
}

/// A file that is deleted unless `keep` is called, so every way out of the
/// upload (an error, a closed connection that drops the future) leaves
/// nothing behind.
struct PartFile {
    path: PathBuf,
    armed: bool,
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The next chunk of `body`, None at its end.
async fn next_chunk(body: &mut Body) -> Option<Result<axum::body::Bytes, axum::Error>> {
    loop {
        let frame = poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await?;
        match frame {
            Ok(frame) => {
                if let Ok(data) = frame.into_data() {
                    return Some(Ok(data));
                }
                // Trailers carry nothing for us.
            }
            Err(error) => return Some(Err(error)),
        }
    }
}

/// How much of a refused body is still read and thrown away, and for how
/// long. A client that is cut off while it is still sending sees a reset
/// connection instead of the answer, so the refusal reads on; past these
/// bounds the connection is dropped.
const DRAIN_LIMIT: u64 = 2 * MAX_UPLOAD;
const DRAIN_TIME: Duration = Duration::from_secs(60);

async fn drain(body: &mut Body) {
    let _ = tokio::time::timeout(DRAIN_TIME, async {
        let mut drained: u64 = 0;
        while let Some(Ok(chunk)) = next_chunk(body).await {
            drained += chunk.len() as u64;
            if drained > DRAIN_LIMIT {
                break;
            }
        }
    })
    .await;
}

/// `POST /api/upload`: the raw body, named by `X-File-Name`, answers
/// `{url, name, size, type}`. It holds no database connection while the body
/// streams: the session is checked first and released.
pub(crate) async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, ApiError> {
    accounts::require_user(&state, &headers).await?;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > MAX_UPLOAD) {
        let mut body = body;
        drain(&mut body).await;
        return Err(ApiError::too_large());
    }
    if declared == Some(0) {
        return Err(empty());
    }
    let name = display_name(headers.get("x-file-name"));
    let extension = safe_extension(&name);

    tokio::fs::create_dir_all(&state.attachment_dir)
        .await
        .map_err(io_error)?;
    let stem = random_hex(16);
    let mut part = PartFile {
        path: state
            .attachment_dir
            .join(format!("{}.part", random_hex(16))),
        armed: true,
    };
    let mut file = tokio::fs::File::create(&part.path)
        .await
        .map_err(io_error)?;
    let mut body = body;
    let mut size: u64 = 0;
    while let Some(chunk) = next_chunk(&mut body).await {
        let chunk = chunk.map_err(|_| ApiError::internal())?;
        size += chunk.len() as u64;
        if size > MAX_UPLOAD {
            // Nothing stays on disk while the rest of the body is read.
            drop(file);
            let _ = tokio::fs::remove_file(&part.path).await;
            drain(&mut body).await;
            return Err(ApiError::too_large());
        }
        file.write_all(&chunk).await.map_err(io_error)?;
    }
    if size == 0 {
        return Err(empty());
    }
    file.flush().await.map_err(io_error)?;
    drop(file);

    let stored = match &extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem,
    };
    tokio::fs::rename(&part.path, state.attachment_dir.join(&stored))
        .await
        .map_err(io_error)?;
    part.armed = false;
    Ok(Json(serde_json::json!({
        "url": format!("/uploads/{stored}"),
        "name": name,
        "size": size,
        "type": content_type(extension.as_deref().unwrap_or("")),
    })))
}

fn empty() -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "Dosya boş.")
}

fn io_error(error: std::io::Error) -> ApiError {
    tracing::error!("upload: {error}");
    ApiError::internal()
}

/// `GET /uploads/<32 hex>[.<ext>]`, no session. The name must have exactly
/// the shape the upload gave, which keeps every other path out of the folder.
pub(crate) async fn download(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    request: Request,
) -> Response {
    let url = format!("/uploads/{name}");
    if !text::is_upload_url(&url) {
        return ApiError::not_found().into_response();
    }
    let extension = name.split_once('.').map_or("", |(_, extension)| extension);
    let mut service = ServeFile::new(state.attachment_dir.join(&name));
    let response = match service.try_call(request).await {
        Ok(response) => response.map(Body::new),
        Err(error) => {
            tracing::error!("upload: {error}");
            return ApiError::internal().into_response();
        }
    };
    if !matches!(
        response.status(),
        StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::NOT_MODIFIED
    ) {
        if response.status() == StatusCode::NOT_FOUND {
            return ApiError::not_found().into_response();
        }
        return response;
    }
    let mut response = response;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(extension)),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    if is_inline(extension) {
        headers.remove(header::CONTENT_DISPOSITION);
    } else {
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    response
}

/// Whether `url` is an upload url whose file is in the upload folder.
#[cfg_attr(not(test), expect(dead_code, reason = "the protocol handlers use it"))]
pub(crate) fn upload_exists(state: &AppState, url: &str) -> bool {
    text::is_upload_url(url)
        && url
            .strip_prefix("/uploads/")
            .is_some_and(|name| state.attachment_dir.join(name).is_file())
}
