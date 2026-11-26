//! Posting messages (docs/PROTOCOL.md "Posting a message").

use crate::{
    app_state::AppState,
    model::{public_message, send_convo_updated},
    now_ms,
};
use serde_json::{json, Value};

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
