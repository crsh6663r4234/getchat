//! The protocol objects (docs/PROTOCOL.md "Objects") as the server sends them.

use crate::accounts::UserRow;
use serde_json::{json, Value};

/// PROTOCOL User. `status` and `custom_status` are what the viewer may see:
/// for oneself the chosen preference (`row.status_pref`) and the text
/// (`row.custom_status`).
pub(crate) fn user_json(row: &UserRow, status: &str, custom_status: &str) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "color": row.color,
        "avatar": row.avatar,
        "about": row.about,
        "customStatus": custom_status,
        "status": status,
        "createdAt": row.created_at,
    })
}
