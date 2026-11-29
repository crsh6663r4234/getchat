//! The messages of docs/PROTOCOL.md: posting (`post_message`) and the client
//! messages `history`, `send`, `edit`, `delete`, `react`, `pin`, `pins`,
//! `typing` and `read`.
//!
//! Every write that touches more than one row is one transaction, and every
//! write carries its own conditions, so racing requests are settled by the
//! database. Message ids come from AUTOINCREMENT and are never reused.

use crate::{
    admission::{allow_action, allow_rate},
    app_state::AppState,
    convos::{error, member_ids, require_member, ConvoRow},
    friends::relation,
    model::{public_message, send_convo_updated},
    now_ms,
    text::{clean, is_reaction_emoji},
    uploads::upload_exists,
    ws::Conn,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// The longest message text, in characters.
const MAX_TEXT: usize = 4000;
/// The most attachments a message has.
const MAX_ATTACHMENTS: usize = 10;
/// How many entries of a client's attachment list are looked at.
const MAX_SCANNED: usize = 100;
/// The longest attachment name and type, in characters.
const MAX_ATTACHMENT_NAME: usize = 120;
const MAX_ATTACHMENT_TYPE: usize = 80;
/// Messages per page of `history`; the server never sends more.
const PAGE: i64 = 50;
/// What `around` returns: up to this many messages at or before the id ...
const AROUND_BEFORE: i64 = 30;
/// ... and up to this many after it.
const AROUND_AFTER: i64 = 20;
/// Distinct reactions per message.
const MAX_REACTIONS: i64 = 20;
/// How often one user's `typing` in one conversation is forwarded.
const TYPING_EVERY: Duration = Duration::from_secs(3);

/// Posts a message of any kind (`text`, `system`, `pin`, `call`): inserts it,
/// sets the conversation's `lastActivity`, moves the sender's read position
/// to it and un-hides the conversation for every member that had it hidden,
/// all in one transaction. Then each un-hidden member gets `convoUpdated`
/// and, after those, every member gets `message`. Returns the new message's
/// id, 0 when the database failed (after logging).
pub(crate) async fn post_message(
    state: &AppState,
    convo_id: i64,
    user_id: i64,
    kind: &str,
    text: &str,
    attachments: &Value,
    reply_to: Option<i64>,
) -> i64 {
    match store(state, convo_id, user_id, kind, text, attachments, reply_to).await {
        Ok((id, unhidden, members)) => {
            for member in unhidden {
                send_convo_updated(state, convo_id, member, false).await;
            }
            if let Some(message) = public_message(&state.db, id).await {
                let event = json!({ "type": "message", "message": message });
                for member in members {
                    state.hub.send_user(member, &event);
                }
            }
            id
        }
        Err(error) => {
            tracing::error!(%error, "could not post a message");
            0
        }
    }
}

/// The transaction of `post_message`: the new id, the members whose
/// conversation was hidden, and all members.
async fn store(
    state: &AppState,
    convo_id: i64,
    user_id: i64,
    kind: &str,
    text: &str,
    attachments: &Value,
    reply_to: Option<i64>,
) -> Result<(i64, Vec<i64>, Vec<i64>), sqlx::Error> {
    let attachments = if attachments.is_array() {
        attachments.to_string()
    } else {
        "[]".to_owned()
    };
    let now = now_ms();
    let mut tx = state.db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO messages (convo_id, user_id, kind, text, attachments, reply_to, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(convo_id)
    .bind(user_id)
    .bind(kind)
    .bind(text)
    .bind(attachments)
    .bind(reply_to)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    sqlx::query("UPDATE convos SET last_activity = ? WHERE id = ?")
        .bind(now)
        .bind(convo_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE convo_members SET last_read_id = MAX(last_read_id, ?) \
         WHERE convo_id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(convo_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    let unhidden: Vec<i64> = sqlx::query_scalar(
        "UPDATE convo_members SET hidden = 0 WHERE convo_id = ? AND hidden = 1 \
         RETURNING user_id",
    )
    .bind(convo_id)
    .fetch_all(&mut *tx)
    .await?;
    let members: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM convo_members WHERE convo_id = ? ORDER BY joined_seq, user_id",
    )
    .bind(convo_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((id, unhidden, members))
}

/// Handles the message messages; true when `kind` is one of them.
pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool {
    if matches!(kind, "react" | "edit") && !allow_action(state, conn.user_id) {
        error(state, conn, "Çok hızlı yazıyorsun, biraz bekle.");
        return true;
    }
    let done = match kind {
        "history" => history(state, conn, msg).await,
        "send" => send(state, conn, msg).await,
        "edit" => edit(state, conn, msg).await,
        "delete" => delete(state, conn, msg).await,
        "react" => react(state, conn, msg).await,
        "pin" => pin(state, conn, msg).await,
        "pins" => pins(state, conn, msg).await,
        "typing" => typing(state, conn, msg).await,
        "read" => read(state, conn, msg).await,
        _ => return false,
    };
    if let Err(error) = done {
        tracing::error!(%error, "could not handle a message");
    }
    true
}

fn int(msg: &Value, key: &str) -> Option<i64> {
    msg.get(key).and_then(Value::as_i64)
}

/// A message as stored, as far as the handlers need it.
struct Stored {
    convo_id: i64,
    user_id: i64,
    kind: String,
    text: String,
    attachments: String,
    pinned: bool,
}

async fn stored(state: &AppState, id: i64) -> Result<Option<Stored>, sqlx::Error> {
    let row: Option<(i64, i64, String, String, String, bool)> = sqlx::query_as(
        "SELECT convo_id, user_id, kind, text, attachments, pinned FROM messages WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(
        |(convo_id, user_id, kind, text, attachments, pinned)| Stored {
            convo_id,
            user_id,
            kind,
            text,
            attachments,
            pinned,
        },
    ))
}

/// Sends `event` to every member of the conversation.
async fn to_members(state: &AppState, convo_id: i64, event: &Value) -> Result<(), sqlx::Error> {
    for member in member_ids(&state.db, convo_id).await? {
        state.hub.send_user(member, event);
    }
    Ok(())
}

/// `messageUpdated` to every member, with the message as stored now.
async fn tell_updated(state: &AppState, convo_id: i64, id: i64) -> Result<(), sqlx::Error> {
    if let Some(message) = public_message(&state.db, id).await {
        to_members(
            state,
            convo_id,
            &json!({ "type": "messageUpdated", "message": message }),
        )
        .await?;
    }
    Ok(())
}

/// Messages by id, as the protocol shows them, in the order of `ids`.
async fn messages_of(state: &AppState, ids: &[i64]) -> Vec<Value> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.extend(public_message(&state.db, *id).await);
    }
    out
}

/// `history {convoId, before?, around?}`.
async fn history(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo_id) = int(msg, "convoId") else {
        return Ok(());
    };
    if require_member(&state.db, convo_id, conn.user_id)
        .await
        .is_none()
    {
        return Ok(());
    }
    let before = int(msg, "before");
    let around = int(msg, "around");
    let (mut ids, has_more) = if let Some(around) = around {
        let mut ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE convo_id = ? AND id <= ? ORDER BY id DESC LIMIT ?",
        )
        .bind(convo_id)
        .bind(around)
        .bind(AROUND_BEFORE)
        .fetch_all(&state.db)
        .await?;
        ids.reverse();
        let after: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE convo_id = ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(convo_id)
        .bind(around)
        .bind(AROUND_AFTER)
        .fetch_all(&state.db)
        .await?;
        ids.extend(after);
        (ids, false)
    } else {
        let mut ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE convo_id = ? AND id < ? ORDER BY id DESC LIMIT ?",
        )
        .bind(convo_id)
        .bind(before.unwrap_or(i64::MAX))
        .bind(PAGE)
        .fetch_all(&state.db)
        .await?;
        ids.reverse();
        let more = ids.len() as i64 == PAGE;
        (ids, more)
    };
    ids.sort_unstable();
    let messages = messages_of(state, &ids).await;
    state.hub.send_conn(
        conn.user_id,
        conn.id,
        &json!({
            "type": "history",
            "convoId": convo_id,
            "messages": messages,
            "hasMore": has_more,
            "before": before,
            "around": around,
        }),
    );
    Ok(())
}

/// Counts this send against the connection's allowance; false when it has
/// used it up. Nothing is written before this passes.
fn allow_send(state: &AppState, conn: &Conn) -> bool {
    let limit = state.send_limit;
    let now = Instant::now();
    let mut sent = match conn.sent.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    while sent
        .front()
        .is_some_and(|at| now.duration_since(*at) >= limit.window)
    {
        sent.pop_front();
    }
    if sent.len() >= limit.count {
        return false;
    }
    sent.push_back(now);
    true
}

/// The attachments of a `send`: well formed, uploaded here, at most ten.
fn attachments_of(state: &AppState, msg: &Value) -> Vec<Value> {
    msg.get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_SCANNED)
        .filter_map(|item| {
            let url = item.get("url").and_then(Value::as_str)?;
            if !upload_exists(state, url) {
                return None;
            }
            let text = |key: &str, max: usize| {
                clean(item.get(key).and_then(Value::as_str).unwrap_or(""), max)
            };
            Some(json!({
                "url": url,
                "name": text("name", MAX_ATTACHMENT_NAME),
                "size": item.get("size").and_then(Value::as_u64).unwrap_or(0),
                "type": text("type", MAX_ATTACHMENT_TYPE),
                "spoiler": item.get("spoiler").and_then(Value::as_bool).unwrap_or(false),
            }))
        })
        .take(MAX_ATTACHMENTS)
        .collect()
}

/// In a DM the two must be friends; otherwise the sender gets the error and
/// this is false.
async fn may_post(state: &AppState, conn: &Conn, convo: &ConvoRow) -> Result<bool, sqlx::Error> {
    if convo.kind != "dm" {
        return Ok(true);
    }
    let other: Option<i64> =
        sqlx::query_scalar("SELECT user_id FROM convo_members WHERE convo_id = ? AND user_id != ?")
            .bind(convo.id)
            .bind(conn.user_id)
            .fetch_optional(&state.db)
            .await?;
    let friends = match other {
        Some(other) => relation(&state.db, conn.user_id, other).await == Some("friend"),
        None => false,
    };
    if !friends {
        error(
            state,
            conn,
            "Mesaj göndermek için arkadaş olmanız gerekiyor.",
        );
    }
    Ok(friends)
}

/// `send {convoId, text, attachments, replyTo}`.
async fn send(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    if !allow_send(state, conn) {
        error(state, conn, "Çok hızlı yazıyorsun, biraz bekle.");
        return Ok(());
    }
    let Some(convo_id) = int(msg, "convoId") else {
        return Ok(());
    };
    let Some(convo) = require_member(&state.db, convo_id, conn.user_id).await else {
        return Ok(());
    };
    if !may_post(state, conn, &convo).await? {
        return Ok(());
    }
    let text = clean(
        msg.get("text").and_then(Value::as_str).unwrap_or(""),
        MAX_TEXT,
    );
    let attachments = attachments_of(state, msg);
    if text.is_empty() && attachments.is_empty() {
        return Ok(());
    }
    let reply_to = match int(msg, "replyTo") {
        Some(reply) => {
            sqlx::query_scalar::<_, i64>("SELECT id FROM messages WHERE id = ? AND convo_id = ?")
                .bind(reply)
                .bind(convo_id)
                .fetch_optional(&state.db)
                .await?
        }
        None => None,
    };
    post_message(
        state,
        convo_id,
        conn.user_id,
        "text",
        &text,
        &Value::Array(attachments),
        reply_to,
    )
    .await;
    Ok(())
}

/// `edit {id, text}`.
async fn edit(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(id) = int(msg, "id") else {
        return Ok(());
    };
    let Some(message) = stored(state, id).await? else {
        return Ok(());
    };
    if message.user_id != conn.user_id
        || message.kind != "text"
        || require_member(&state.db, message.convo_id, conn.user_id)
            .await
            .is_none()
    {
        return Ok(());
    }
    let text = clean(
        msg.get("text").and_then(Value::as_str).unwrap_or(""),
        MAX_TEXT,
    );
    let has_attachments =
        serde_json::from_str::<Vec<Value>>(&message.attachments).is_ok_and(|list| !list.is_empty());
    if text == message.text || (text.is_empty() && !has_attachments) {
        return Ok(());
    }
    let changed = sqlx::query(
        "UPDATE messages SET text = ?, edited_at = ? \
         WHERE id = ? AND user_id = ? AND kind = 'text' AND text != ?",
    )
    .bind(&text)
    .bind(now_ms())
    .bind(id)
    .bind(conn.user_id)
    .bind(&text)
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed > 0 {
        tell_updated(state, message.convo_id, id).await?;
    }
    Ok(())
}

/// `delete {id}`: the message and its reactions go in one transaction.
async fn delete(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(id) = int(msg, "id") else {
        return Ok(());
    };
    let Some(message) = stored(state, id).await? else {
        return Ok(());
    };
    let Some(convo) = require_member(&state.db, message.convo_id, conn.user_id).await else {
        return Ok(());
    };
    let owns_group = convo.kind == "group" && convo.owner_id == Some(conn.user_id);
    if message.user_id != conn.user_id && !owns_group {
        return Ok(());
    }
    let members = member_ids(&state.db, message.convo_id).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM reactions WHERE message_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let deleted = sqlx::query("DELETE FROM messages WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    if deleted > 0 {
        let event = json!({ "type": "messageDeleted", "id": id, "convoId": message.convo_id });
        for member in members {
            state.hub.send_user(member, &event);
        }
    }
    Ok(())
}

/// `react {id, emoji}`: toggles the sender's reaction. Removing and adding
/// are statements of one transaction; the add itself checks the limit of
/// distinct emoji, so racing reactions cannot exceed it.
async fn react(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let (Some(id), Some(emoji)) = (int(msg, "id"), msg.get("emoji").and_then(Value::as_str)) else {
        return Ok(());
    };
    if !is_reaction_emoji(emoji) {
        return Ok(());
    }
    let Some(message) = stored(state, id).await? else {
        return Ok(());
    };
    if require_member(&state.db, message.convo_id, conn.user_id)
        .await
        .is_none()
    {
        return Ok(());
    }
    let mut tx = state.db.begin().await?;
    let removed =
        sqlx::query("DELETE FROM reactions WHERE message_id = ? AND user_id = ? AND emoji = ?")
            .bind(id)
            .bind(conn.user_id)
            .bind(emoji)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    let added = if removed == 0 {
        sqlx::query(
            "INSERT INTO reactions (message_id, user_id, emoji, created_at) \
             SELECT ?1, ?2, ?3, ?4 WHERE \
             EXISTS (SELECT 1 FROM reactions WHERE message_id = ?1 AND emoji = ?3) \
             OR (SELECT COUNT(DISTINCT emoji) FROM reactions WHERE message_id = ?1) < ?5",
        )
        .bind(id)
        .bind(conn.user_id)
        .bind(emoji)
        .bind(now_ms())
        .bind(MAX_REACTIONS)
        .execute(&mut *tx)
        .await?
        .rows_affected()
    } else {
        0
    };
    tx.commit().await?;
    if removed == 0 && added == 0 {
        error(state, conn, "Bu mesaja daha fazla farklı tepki eklenemez.");
        return Ok(());
    }
    tell_updated(state, message.convo_id, id).await
}

/// `pin {id, pinned}`: `text` messages only; pinning posts a `pin` message.
/// Setting what is already set does nothing.
async fn pin(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let (Some(id), Some(pinned)) = (int(msg, "id"), msg.get("pinned").and_then(Value::as_bool))
    else {
        return Ok(());
    };
    let Some(message) = stored(state, id).await? else {
        return Ok(());
    };
    if message.kind != "text" || message.pinned == pinned {
        return Ok(());
    }
    let Some(convo) = require_member(&state.db, message.convo_id, conn.user_id).await else {
        return Ok(());
    };
    // Pinning posts a message, so it counts as sending: the same limit and
    // the same friendship rule, both before any write.
    if pinned {
        if !allow_send(state, conn) {
            error(state, conn, "Çok hızlı yazıyorsun, biraz bekle.");
            return Ok(());
        }
        if !may_post(state, conn, &convo).await? {
            return Ok(());
        }
    }
    let changed = sqlx::query(
        "UPDATE messages SET pinned = ? WHERE id = ? AND kind = 'text' AND pinned != ?",
    )
    .bind(pinned)
    .bind(id)
    .bind(pinned)
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(());
    }
    tell_updated(state, message.convo_id, id).await?;
    if pinned {
        post_message(
            state,
            message.convo_id,
            conn.user_id,
            "pin",
            &json!({ "messageId": id }).to_string(),
            &json!([]),
            None,
        )
        .await;
    }
    Ok(())
}

/// `pins {convoId}`: the 50 newest pinned messages, newest first (by id, since the
/// time of pinning is not stored).
async fn pins(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo_id) = int(msg, "convoId") else {
        return Ok(());
    };
    if require_member(&state.db, convo_id, conn.user_id)
        .await
        .is_none()
    {
        return Ok(());
    }
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM messages WHERE convo_id = ? AND pinned = 1 AND kind = 'text' \
         ORDER BY id DESC LIMIT ?",
    )
    .bind(convo_id)
    .bind(PAGE)
    .fetch_all(&state.db)
    .await?;
    let messages = messages_of(state, &ids).await;
    state.hub.send_conn(
        conn.user_id,
        conn.id,
        &json!({ "type": "pins", "convoId": convo_id, "messages": messages }),
    );
    Ok(())
}

/// `typing {convoId}`: to every connection of the members but the sending one.
async fn typing(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo_id) = int(msg, "convoId") else {
        return Ok(());
    };
    if require_member(&state.db, convo_id, conn.user_id)
        .await
        .is_none()
    {
        return Ok(());
    }
    // At most once per 3 s per user and conversation (R17).
    if !allow_rate(
        state,
        &format!("typing:{}:{convo_id}", conn.user_id),
        1,
        TYPING_EVERY,
    ) {
        return Ok(());
    }
    let event = json!({ "type": "typing", "convoId": convo_id, "userId": conn.user_id });
    for member in member_ids(&state.db, convo_id).await? {
        if member == conn.user_id {
            state.hub.send_user_except(member, conn.id, &event);
        } else {
            state.hub.send_user(member, &event);
        }
    }
    Ok(())
}

/// `read {convoId, messageId}`: the read position becomes the larger of the
/// two, but never beyond the newest message of the conversation (a position
/// in the future would mark messages not yet written as read).
async fn read(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let (Some(convo_id), Some(message_id)) = (int(msg, "convoId"), int(msg, "messageId")) else {
        return Ok(());
    };
    if require_member(&state.db, convo_id, conn.user_id)
        .await
        .is_none()
    {
        return Ok(());
    }
    sqlx::query(
        "UPDATE convo_members SET last_read_id = MAX(last_read_id, MIN(?1, \
         (SELECT COALESCE(MAX(id), 0) FROM messages WHERE convo_id = ?2))) \
         WHERE convo_id = ?2 AND user_id = ?3",
    )
    .bind(message_id)
    .bind(convo_id)
    .bind(conn.user_id)
    .execute(&state.db)
    .await?;
    send_convo_updated(state, convo_id, conn.user_id, false).await;
    Ok(())
}
