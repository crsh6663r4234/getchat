//! The profile messages of docs/PROTOCOL.md: `setStatus`, `idle` and
//! `updateProfile`.

use crate::{
    accounts::{user_by_id, UserRow},
    app_state::AppState,
    model::broadcast_user,
    text::{clean, is_color},
    uploads::upload_exists,
    ws::Conn,
};
use serde_json::Value;

const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];
const MAX_CUSTOM_STATUS: usize = 80;
const MAX_ABOUT: usize = 190;

/// Handles the profile messages; true when `kind` is one of them.
pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool {
    match kind {
        "setStatus" => set_status(state, conn, msg).await,
        "idle" => idle(state, conn, msg).await,
        "updateProfile" => update_profile(state, conn, msg).await,
        _ => return false,
    }
    true
}

async fn current(state: &AppState, conn: &Conn) -> Option<UserRow> {
    match user_by_id(&state.db, conn.user_id).await {
        Ok(row) => row,
        Err(error) => {
            tracing::error!(%error, "could not load a user");
            None
        }
    }
}

fn log_failure(result: Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error>) -> bool {
    match result {
        Ok(_) => true,
        Err(error) => {
            tracing::error!(%error, "could not store a profile change");
            false
        }
    }
}

async fn set_status(state: &AppState, conn: &Conn, msg: &Value) {
    let Some(row) = current(state, conn).await else {
        return;
    };
    let status = msg
        .get("status")
        .and_then(Value::as_str)
        .filter(|status| STATUSES.contains(status))
        .unwrap_or(&row.status_pref);
    let custom_status = msg.get("customStatus").and_then(Value::as_str).map_or_else(
        || row.custom_status.clone(),
        |text| clean(text, MAX_CUSTOM_STATUS),
    );
    if status == row.status_pref && custom_status == row.custom_status {
        return;
    }
    let stored = sqlx::query("UPDATE users SET status_pref = ?, custom_status = ? WHERE id = ?")
        .bind(status)
        .bind(&custom_status)
        .bind(row.id)
        .execute(&state.db)
        .await;
    if log_failure(stored) {
        broadcast_user(state, row.id).await;
    }
}

async fn idle(state: &AppState, conn: &Conn, msg: &Value) {
    let Some(idle) = msg.get("idle").and_then(Value::as_bool) else {
        return;
    };
    let was_idle = state.hub.is_idle(conn.user_id);
    state.hub.set_idle(conn.user_id, conn.id, idle);
    if state.hub.is_idle(conn.user_id) == was_idle {
        return;
    }
    // Others see the idle flag only while the preference is `online`.
    if current(state, conn)
        .await
        .is_some_and(|row| row.status_pref == "online")
    {
        broadcast_user(state, conn.user_id).await;
    }
}

async fn update_profile(state: &AppState, conn: &Conn, msg: &Value) {
    let Some(row) = current(state, conn).await else {
        return;
    };
    let color = msg
        .get("color")
        .and_then(Value::as_str)
        .filter(|color| is_color(color))
        .map_or_else(|| row.color.clone(), str::to_owned);
    let avatar = match msg.get("avatar") {
        Some(Value::Null) => None,
        Some(Value::String(url)) if upload_exists(state, url) => Some(url.clone()),
        _ => row.avatar.clone(),
    };
    let about = msg
        .get("about")
        .and_then(Value::as_str)
        .map_or_else(|| row.about.clone(), |text| clean(text, MAX_ABOUT));
    if color == row.color && avatar == row.avatar && about == row.about {
        return;
    }
    let stored = sqlx::query("UPDATE users SET color = ?, avatar = ?, about = ? WHERE id = ?")
        .bind(&color)
        .bind(&avatar)
        .bind(&about)
        .bind(row.id)
        .execute(&state.db)
        .await;
    if log_failure(stored) {
        broadcast_user(state, row.id).await;
    }
}
