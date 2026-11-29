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

/// How many uploads one user may make per hour (R16).
const UPLOADS_PER_HOUR: usize = 60;
const UPLOAD_WINDOW: Duration = Duration::from_secs(60 * 60);

/// The suffix of a file that is still being written. It never has the shape
/// of an upload name (`<stem>.<ext>` with one dot), so a finished upload with
/// the extension `part` is never taken for one.
const PART_SUFFIX: &str = ".upload.part";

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
    let user = accounts::require_user(&state, &headers).await?;
    if !allow_rate(
        &state,
        &format!("upload:{}", user.id),
        UPLOADS_PER_HOUR,
        UPLOAD_WINDOW,
    ) {
        // Nothing is stored; the body is read and thrown away so the client
        // sees the answer (as for a body over the limit).
        let mut body = body;
        drain(&mut body).await;
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Çok fazla yükleme. Biraz sonra tekrar dene.",
        ));
    }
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
            .join(format!("{}{PART_SUFFIX}", random_hex(16))),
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
pub(crate) fn upload_exists(state: &AppState, url: &str) -> bool {
    text::is_upload_url(url)
        && url
            .strip_prefix("/uploads/")
            .is_some_and(|name| state.attachment_dir.join(name).is_file())
}

/// How often the upload folder is swept, how old an unreferenced upload and
/// a leftover part file must be before the sweep deletes them (R16).
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);
const UNREFERENCED_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const PART_AGE: Duration = Duration::from_secs(60 * 60);

/// Sweeps the upload folder now and then every hour, in a task of its own.
pub(crate) fn spawn_upload_sweep(state: AppState) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(SWEEP_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            sweep_uploads(&state).await;
        }
    });
}

/// Deletes the uploads older than a day that no message attachment, user
/// avatar or conversation icon references, and the part files older than an
/// hour. Other files in the folder are left alone.
pub(crate) async fn sweep_uploads(state: &AppState) {
    let mut entries = match tokio::fs::read_dir(&state.attachment_dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::error!("upload sweep: {error}");
            return;
        }
    };
    let now = SystemTime::now();
    loop {
        let entry = match entries.next_entry().await {
            Ok(Some(entry)) => entry,
            Ok(None) => break,
            Err(error) => {
                tracing::error!("upload sweep: {error}");
                break;
            }
        };
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(metadata) = entry.metadata().await else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Some(age) = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
        else {
            continue;
        };
        let url = format!("/uploads/{name}");
        let delete = if is_part_name(&name) {
            age > PART_AGE
        } else if text::is_upload_url(&url) {
            age > UNREFERENCED_AGE && !is_referenced(&state.db, &url).await
        } else {
            false
        };
        if delete {
            if let Err(error) = tokio::fs::remove_file(entry.path()).await {
                tracing::warn!("upload sweep: could not delete {name}: {error}");
            }
        }
    }
}

/// `<32 hex>.upload.part`, the name of an upload still being written.
fn is_part_name(name: &str) -> bool {
    name.strip_suffix(PART_SUFFIX).is_some_and(|stem| {
        stem.len() == 32
            && stem
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether a message attachment, a user avatar or a conversation icon uses
/// `url`. A failed query counts as referenced, so nothing is deleted then.
async fn is_referenced(db: &SqlitePool, url: &str) -> bool {
    let found = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM users WHERE avatar = ?1)              OR EXISTS (SELECT 1 FROM convos WHERE icon = ?1)              OR EXISTS (SELECT 1 FROM messages, json_each(messages.attachments) AS item                  WHERE json_valid(messages.attachments)                  AND json_extract(item.value, '$.url') = ?1)",
    )
    .bind(url)
    .fetch_one(db)
    .await;
    found.unwrap_or_else(|error| {
        tracing::error!(%error, "upload sweep: could not check the references");
        true
    })
}
