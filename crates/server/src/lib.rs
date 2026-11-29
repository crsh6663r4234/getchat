use std::{
    collections::{HashMap, VecDeque},
    env,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    SqlitePool,
};
mod accounts;
mod admission;
mod api_error;
mod app_state;
mod call_media;
mod calls;
mod convos;
mod database;
mod friends;
mod hub;
mod messages;
mod model;
mod profile;
pub mod ratelimit;
mod secrets;
pub mod self_update;
mod startup;
mod text;
mod uploads;
mod ws;

use admission::*;
use api_error::*;
use app_state::*;
pub use app_state::{build_state, build_state_with_attachment_dir, AppState};
use database::*;
pub use database::{
    is_pre_upgrade_backup_error, open_database, resolve_database_path, PreUpgradeBackupError,
};
use secrets::*;
pub use startup::{bind_default, run_standalone, serve};

/// The version this server binary was built as; `/health` reports it so
/// clients can tell an older server apart and the self-updater can compare.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Milliseconds since the Unix epoch, the protocol's unit of time.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/health",
            get(|| async {
                Json(serde_json::json!({
                    "status": "ok",
                    "service": "ghostchat",
                    "version": SERVER_VERSION,
                }))
            }),
        )
        .route(
            "/api/info",
            get(|State(state): State<AppState>| async move {
                Json(serde_json::json!({
                    "name": "Muhabbet",
                    "version": SERVER_VERSION,
                    "inviteRequired": state.invite_code.is_some(),
                    "iceServers": [],
                }))
            }),
        )
        .route("/api/register", post(accounts::register))
        .route("/api/recover", post(accounts::recover))
        .route("/api/logout", post(accounts::logout))
        .route("/api/me", get(accounts::me))
        .route("/api/me/recovery-key", post(accounts::rotate_recovery_key))
        .route(
            "/api/upload",
            post(uploads::upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/uploads/*name", get(uploads::download))
        .route("/ws", get(ws::upgrade))
        .fallback(|| async { ApiError::not_found() })
        .layer(DefaultBodyLimit::max(96 * 1024))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            distributed_admission,
        ))
        // Outermost, so that admission refusals carry the headers too.
        .layer(axum::middleware::from_fn(cors))
        .with_state(state)
}

/// PROTOCOL CORS: every answer allows any origin, the headers and the
/// methods of the API, and `OPTIONS` is answered 204 here.
async fn cors(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let mut response = if request.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization, Content-Type, X-File-Name"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    response
}

#[cfg(test)]
mod tests;
