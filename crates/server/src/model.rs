//! The protocol objects (docs/PROTOCOL.md "Objects") as the server sends them.

use crate::{
    accounts::{user_by_id, UserRow, USER_COLUMNS},
    app_state::AppState,
    text::name_key,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;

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

/// The User object of `row` as `viewer_id` sees it. Others see `offline`
/// (and no custom status) for a user without a live connection or with the
/// preference `invisible`, `idle` for the preference `online` while every
/// connection is idle, and otherwise the preference.
pub(crate) fn public_user(state: &AppState, row: &UserRow, viewer_id: i64) -> Value {
    if viewer_id == row.id {
        return user_json(row, &row.status_pref, &row.custom_status);
    }
    if !state.hub.is_online(row.id) || row.status_pref == "invisible" {
        return user_json(row, "offline", "");
    }
    let status = if row.status_pref == "online" && state.hub.is_idle(row.id) {
        "idle"
    } else {
        &row.status_pref
    };
    user_json(row, status, &row.custom_status)
}

/// A query result, or what the type defaults to (after logging) when the
/// database failed.
fn logged<T: Default>(what: &str, result: Result<T, sqlx::Error>) -> T {
    result.unwrap_or_else(|error| {
        tracing::error!(%error, "could not load {what}");
        T::default()
    })
}

/// The users with these ids, ordered by id.
pub(crate) async fn users_by_ids(db: &SqlitePool, ids: &[i64]) -> Vec<UserRow> {
    if ids.is_empty() {
        return Vec::new();
    }
    // The ids are integers, so listing them in the query is safe.
    let list: Vec<String> = ids.iter().map(i64::to_string).collect();
    let query = format!(
        "SELECT {USER_COLUMNS} FROM users WHERE users.id IN ({}) ORDER BY users.id",
        list.join(",")
    );
    logged("users", sqlx::query_as(&query).fetch_all(db).await)
}

/// The related users of `user_id` (PROTOCOL "Related users"), the user
/// included.
pub(crate) async fn related_user_ids(db: &SqlitePool, user_id: i64) -> Vec<i64> {
    let ids = sqlx::query_scalar(
        "SELECT ?1 \
         UNION SELECT CASE WHEN a = ?1 THEN b ELSE a END FROM friendships WHERE a = ?1 OR b = ?1 \
         UNION SELECT mine.user_id FROM convo_members AS mine \
             JOIN convo_members AS theirs ON theirs.convo_id = mine.convo_id \
             WHERE theirs.user_id = ?1",
    )
    .bind(user_id)
    .fetch_all(db)
    .await;
    let mut ids: Vec<i64> = logged("related users", ids);
    if !ids.contains(&user_id) {
        ids.push(user_id);
    }
    ids
}

/// The users who see `user_id`'s live presence and profile changes (R14): the
/// user, the accepted friends and the co-members of a group. A pending row or
/// a DM alone does not count.
pub(crate) async fn presence_user_ids(db: &SqlitePool, user_id: i64) -> Vec<i64> {
    let ids = sqlx::query_scalar(
        "SELECT ?1          UNION SELECT CASE WHEN a = ?1 THEN b ELSE a END FROM friendships              WHERE (a = ?1 OR b = ?1) AND status = 'accepted'          UNION SELECT mine.user_id FROM convo_members AS mine              JOIN convo_members AS theirs ON theirs.convo_id = mine.convo_id              JOIN convos ON convos.id = mine.convo_id AND convos.kind = 'group'              WHERE theirs.user_id = ?1",
    )
    .bind(user_id)
    .fetch_all(db)
    .await;
    let mut ids: Vec<i64> = logged("presence users", ids);
    if !ids.contains(&user_id) {
        ids.push(user_id);
    }
    ids
}

/// `public_user`, except that a viewer who does not see the user's presence
/// (`sees_presence` false, see `presence_user_ids`) gets `offline` and no
/// custom status.
pub(crate) fn seen_user(
    state: &AppState,
    row: &UserRow,
    viewer_id: i64,
    sees_presence: bool,
) -> Value {
    if sees_presence || viewer_id == row.id {
        public_user(state, row, viewer_id)
    } else {
        user_json(row, "offline", "")
    }
}

/// The ids of the conversations `user_id` belongs to, newest activity first.
pub(crate) async fn convo_ids_of(db: &SqlitePool, user_id: i64) -> Vec<i64> {
    logged(
        "conversations",
        sqlx::query_scalar(
            "SELECT convos.id FROM convos \
             JOIN convo_members ON convo_members.convo_id = convos.id \
             WHERE convo_members.user_id = ? ORDER BY convos.last_activity DESC, convos.id DESC",
        )
        .bind(user_id)
        .fetch_all(db)
        .await,
    )
}

/// Whether `text` mentions the user whose `name_key` is `viewer_key`: in
/// `name_key(text)`, an `@` at the start or after whitespace, then the key,
/// then the end of the text or a character that is not a letter or digit.
pub(crate) fn mentions(text: &str, viewer_key: &str) -> bool {
    if viewer_key.is_empty() {
        return false;
    }
    let key = name_key(text);
    let mut from = 0;
    while let Some(offset) = key[from..].find('@') {
        let at = from + offset;
        let after_space = key[..at]
            .chars()
            .next_back()
            .map_or(true, char::is_whitespace);
        if after_space {
            if let Some(rest) = key[at + 1..].strip_prefix(viewer_key) {
                if rest.chars().next().map_or(true, |c| !c.is_alphanumeric()) {
                    return true;
                }
            }
        }
        from = at + 1;
    }
    false
}

type ConvoRow = (
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    i64,
);

async fn convo_for(
    db: &SqlitePool,
    convo_id: i64,
    viewer: &UserRow,
) -> Result<Option<Value>, sqlx::Error> {
    let Some((id, kind, name, icon, owner_id, last_activity)) = sqlx::query_as::<_, ConvoRow>(
        "SELECT id, kind, name, icon, owner_id, last_activity FROM convos WHERE id = ?",
    )
    .bind(convo_id)
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let Some((last_read_id, hidden)) = sqlx::query_as::<_, (i64, bool)>(
        "SELECT last_read_id, hidden FROM convo_members WHERE convo_id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(viewer.id)
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let members: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM convo_members WHERE convo_id = ? ORDER BY joined_seq, user_id",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    let unread: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE convo_id = ? AND id > ? AND user_id != ?",
    )
    .bind(id)
    .bind(last_read_id)
    .bind(viewer.id)
    .fetch_one(db)
    .await?;
    let mentioned = if kind == "group" {
        let texts: Vec<String> = sqlx::query_scalar(
            "SELECT text FROM messages WHERE convo_id = ? AND id > ? AND user_id != ? \
             AND kind = 'text' AND instr(text, '@') > 0",
        )
        .bind(id)
        .bind(last_read_id)
        .bind(viewer.id)
        .fetch_all(db)
        .await?;
        texts
            .iter()
            .filter(|text| mentions(text, &viewer.name_key))
            .count()
    } else {
        0
    };
    let last_message_id: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM messages WHERE convo_id = ?")
            .bind(id)
            .fetch_one(db)
            .await?;
    Ok(Some(json!({
        "id": id,
        "kind": kind,
        "name": name,
        "icon": icon,
        "ownerId": owner_id,
        "members": members,
        "lastActivity": last_activity,
        "lastReadId": last_read_id,
        "hidden": hidden,
        "unread": unread,
        "mentions": mentioned,
        "lastMessageId": last_message_id,
        "call": null,
    })))
}

/// A user row, None (after logging) when it is missing or the database
/// failed.
async fn load_user(db: &SqlitePool, id: i64) -> Option<UserRow> {
    user_by_id(db, id).await.unwrap_or_else(|error| {
        tracing::error!(%error, "could not load a user");
        None
    })
}

/// The Convo object as `viewer_id` sees it; None when the conversation does
/// not exist or the viewer is not a member.
pub(crate) async fn public_convo(state: &AppState, convo_id: i64, viewer_id: i64) -> Option<Value> {
    let viewer = load_user(&state.db, viewer_id).await?;
    let mut convo = convo_for(&state.db, convo_id, &viewer)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "could not load a conversation");
            None
        })?;
    convo["call"] = crate::calls::active_call(state, convo_id);
    Some(convo)
}

/// The member user objects of a conversation as `viewer_id` sees them.
pub(crate) async fn convo_users(state: &AppState, convo_id: i64, viewer_id: i64) -> Vec<Value> {
    let ids: Vec<i64> = logged(
        "conversation members",
        sqlx::query_scalar(
            "SELECT user_id FROM convo_members WHERE convo_id = ? ORDER BY joined_seq, user_id",
        )
        .bind(convo_id)
        .fetch_all(&state.db)
        .await,
    );
    let presence = presence_user_ids(&state.db, viewer_id).await;
    users_by_ids(&state.db, &ids)
        .await
        .iter()
        .map(|row| seen_user(state, row, viewer_id, presence.contains(&row.id)))
        .collect()
}

/// Sends `userUpdated` to the user and to every online user who sees the
/// user's presence (`presence_user_ids`), each with their own view. Call it
/// whenever what others see of the user changes.
pub(crate) async fn broadcast_user(state: &AppState, user_id: i64) {
    let Some(row) = load_user(&state.db, user_id).await else {
        return;
    };
    for id in presence_user_ids(&state.db, user_id).await {
        if state.hub.is_online(id) {
            let event = json!({ "type": "userUpdated", "user": public_user(state, &row, id) });
            state.hub.send_user(id, &event);
        }
    }
}

/// The update for a connection opening or closing (or the overall idle flag
/// changing with it): `broadcast_user`, but for a user whose preference is
/// `invisible` only to the user's own connections (R15).
pub(crate) async fn broadcast_connection_change(state: &AppState, user_id: i64) {
    let Some(row) = load_user(&state.db, user_id).await else {
        return;
    };
    if row.status_pref == "invisible" {
        let event = json!({ "type": "userUpdated", "user": public_user(state, &row, user_id) });
        state.hub.send_user(user_id, &event);
    } else {
        broadcast_user(state, user_id).await;
    }
}

/// Sends `convoUpdated {convo, users, open?}` to every connection of
/// `user_id`, with the convo and the member users as that user sees them
/// (read from the current state). `open` asks the client to show it.
pub(crate) async fn send_convo_updated(state: &AppState, convo_id: i64, user_id: i64, open: bool) {
    let Some(convo) = public_convo(state, convo_id, user_id).await else {
        return;
    };
    let mut event = json!({
        "type": "convoUpdated",
        "convo": convo,
        "users": convo_users(state, convo_id, user_id).await,
    });
    if open {
        event["open"] = json!(true);
    }
    state.hub.send_user(user_id, &event);
}

/// The longest reply text, in characters.
const REPLY_TEXT: usize = 200;

type MessageRow = (
    i64,
    i64,
    i64,
    String,
    String,
    String,
    Option<i64>,
    Option<i64>,
    bool,
    i64,
);

/// The Message object, None when the message does not exist (or the
/// database failed, after logging).
pub(crate) async fn public_message(db: &SqlitePool, message_id: i64) -> Option<Value> {
    let row = sqlx::query_as::<_, MessageRow>(
        "SELECT id, convo_id, user_id, kind, text, attachments, reply_to, edited_at, pinned,          created_at FROM messages WHERE id = ?",
    )
    .bind(message_id)
    .fetch_optional(db)
    .await;
    let (id, convo_id, user_id, kind, text, attachments, reply_to, edited_at, pinned, created_at) =
        logged("a message", row)?;
    let reply = match reply_to {
        None => Value::Null,
        Some(reply_id) => reply_object(db, reply_id).await,
    };
    let reactions: Vec<(String, i64)> = logged(
        "reactions",
        sqlx::query_as("SELECT emoji, user_id FROM reactions WHERE message_id = ? ORDER BY rowid")
            .bind(id)
            .fetch_all(db)
            .await,
    );
    let mut grouped: Vec<(String, Vec<i64>)> = Vec::new();
    for (emoji, reactor) in reactions {
        match grouped.iter_mut().find(|(known, _)| *known == emoji) {
            Some((_, users)) => users.push(reactor),
            None => grouped.push((emoji, vec![reactor])),
        }
    }
    let reactions: Vec<Value> = grouped
        .into_iter()
        .map(|(emoji, users)| json!({ "emoji": emoji, "users": users }))
        .collect();
    Some(json!({
        "id": id,
        "convoId": convo_id,
        "userId": user_id,
        "kind": kind,
        "text": text,
        "attachments": serde_json::from_str::<Value>(&attachments).unwrap_or_else(|_| json!([])),
        "reply": reply,
        "editedAt": edited_at,
        "pinned": pinned,
        "createdAt": created_at,
        "reactions": reactions,
    }))
}

/// `{id, userId, text, hasAttachments}` for a message that still exists,
/// else `{id, deleted: true}`.
async fn reply_object(db: &SqlitePool, reply_id: i64) -> Value {
    let row: Option<(i64, String, String)> = logged(
        "a reply",
        sqlx::query_as("SELECT user_id, text, attachments FROM messages WHERE id = ?")
            .bind(reply_id)
            .fetch_optional(db)
            .await,
    );
    match row {
        None => json!({ "id": reply_id, "deleted": true }),
        Some((user_id, text, attachments)) => {
            let has_attachments = serde_json::from_str::<Vec<Value>>(&attachments)
                .map_or(false, |list| !list.is_empty());
            json!({
                "id": reply_id,
                "userId": user_id,
                "text": text.chars().take(REPLY_TEXT).collect::<String>(),
                "hasAttachments": has_attachments,
            })
        }
    }
}
