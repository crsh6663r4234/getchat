//! The conversation messages of docs/PROTOCOL.md: `openDm`, `closeConvo`,
//! `createGroup`, `groupAdd`, `groupLeave`, `groupRemove` and `groupEdit`.
//!
//! Every change of membership is made by statements that carry their own
//! conditions (the unique `dm_key`, the member limit, the owner check), so
//! racing requests are settled by the database and not by a look beforehand.

use crate::{
    app_state::AppState, friends::relation, messages::post_message, model::send_convo_updated,
    now_ms, text::clean, uploads::upload_exists, ws::Conn,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;

/// The most members a group has.
const MAX_MEMBERS: i64 = 10;
/// The longest group name, in characters.
const MAX_NAME: usize = 40;

/// A conversation as stored.
#[derive(sqlx::FromRow)]
pub(crate) struct ConvoRow {
    pub(crate) id: i64,
    pub(crate) kind: String,
    pub(crate) name: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) owner_id: Option<i64>,
    #[allow(dead_code)]
    pub(crate) last_activity: i64,
    #[allow(dead_code)]
    pub(crate) created_at: i64,
}

/// The conversation when `user_id` is a member of it; None otherwise (or
/// when the database failed, after logging).
pub(crate) async fn require_member(
    db: &SqlitePool,
    convo_id: i64,
    user_id: i64,
) -> Option<ConvoRow> {
    let row = sqlx::query_as::<_, ConvoRow>(
        "SELECT convos.id, convos.kind, convos.name, convos.icon, convos.owner_id, \
         convos.last_activity, convos.created_at FROM convos \
         JOIN convo_members ON convo_members.convo_id = convos.id \
         WHERE convos.id = ? AND convo_members.user_id = ?",
    )
    .bind(convo_id)
    .bind(user_id)
    .fetch_optional(db)
    .await;
    row.unwrap_or_else(|error| {
        tracing::error!(%error, "could not load a conversation");
        None
    })
}

/// Handles the conversation messages; true when `kind` is one of them.
pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool {
    let done = match kind {
        "openDm" => open_dm_message(state, conn, msg).await,
        "closeConvo" => close(state, conn, msg).await,
        "createGroup" => create_group(state, conn, msg).await,
        "groupAdd" => group_add(state, conn, msg).await,
        "groupLeave" => group_leave(state, conn, msg).await,
        "groupRemove" => group_remove(state, conn, msg).await,
        "groupEdit" => group_edit(state, conn, msg).await,
        _ => return false,
    };
    if let Err(error) = done {
        tracing::error!(%error, "could not change a conversation");
    }
    true
}

/// How many entries of a client's id list are looked at; a frame may carry
/// tens of thousands, and no group has more than `MAX_MEMBERS` members.
const MAX_LISTED: usize = 4 * MAX_MEMBERS as usize;

/// The integers among the first `MAX_LISTED` entries of a JSON array, each
/// once, in order.
fn id_list(msg: &Value, key: &str) -> Vec<i64> {
    let mut seen = HashSet::new();
    msg.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_LISTED)
        .filter_map(Value::as_i64)
        .filter(|id| seen.insert(*id))
        .collect()
}

/// `convoUpdated` to every member.
async fn tell_members(state: &AppState, convo_id: i64) -> Result<(), sqlx::Error> {
    for member in member_ids(&state.db, convo_id).await? {
        send_convo_updated(state, convo_id, member, false).await;
    }
    Ok(())
}

pub(crate) async fn member_ids(db: &SqlitePool, convo_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT user_id FROM convo_members WHERE convo_id = ? ORDER BY joined_seq, user_id",
    )
    .bind(convo_id)
    .fetch_all(db)
    .await
}

pub(crate) fn error(state: &AppState, conn: &Conn, message: &str) {
    state.hub.send_conn(
        conn.user_id,
        conn.id,
        &json!({ "type": "error", "message": message }),
    );
}

/// The DM of `me` and `other`, created hidden for `other` when missing, and
/// shown again for `me`; None when `other` is not an accepted friend (R14).
async fn open_dm(state: &AppState, me: i64, other: i64) -> Result<Option<i64>, sqlx::Error> {
    if other == me || relation(&state.db, me, other).await != Some("friend") {
        return Ok(None);
    }
    let key = format!("{}:{}", me.min(other), me.max(other));
    let now = now_ms();
    let mut tx = state.db.begin().await?;
    // The first statement writes: the transaction holds the write lock from
    // here on, and the unique key lets only one creator win.
    let created = sqlx::query(
        "INSERT OR IGNORE INTO convos (kind, dm_key, last_activity, created_at) \
         VALUES ('dm', ?, ?, ?)",
    )
    .bind(&key)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    let convo_id: i64 = sqlx::query_scalar("SELECT id FROM convos WHERE dm_key = ?")
        .bind(&key)
        .fetch_one(&mut *tx)
        .await?;
    if created {
        for (seq, user, hidden) in [(1, me, 0), (2, other, 1)] {
            sqlx::query(
                "INSERT INTO convo_members (convo_id, user_id, joined_seq, hidden) \
                 VALUES (?, ?, ?, ?)",
            )
            .bind(convo_id)
            .bind(user)
            .bind(seq)
            .bind(hidden)
            .execute(&mut *tx)
            .await?;
        }
    } else {
        sqlx::query("UPDATE convo_members SET hidden = 0 WHERE convo_id = ? AND user_id = ?")
            .bind(convo_id)
            .bind(me)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Some(convo_id))
}

async fn open_dm_message(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(other) = msg.get("userId").and_then(Value::as_i64) else {
        return Ok(());
    };
    if let Some(convo_id) = open_dm(state, conn.user_id, other).await? {
        send_convo_updated(state, convo_id, conn.user_id, true).await;
    }
    Ok(())
}

async fn close(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo_id) = msg.get("convoId").and_then(Value::as_i64) else {
        return Ok(());
    };
    let Some(convo) = require_member(&state.db, convo_id, conn.user_id).await else {
        return Ok(());
    };
    sqlx::query("UPDATE convo_members SET hidden = 1 WHERE convo_id = ? AND user_id = ?")
        .bind(convo.id)
        .bind(conn.user_id)
        .execute(&state.db)
        .await?;
    send_convo_updated(state, convo.id, conn.user_id, false).await;
    Ok(())
}

/// The first `limit` ids in `ids` that are friends of `me`.
async fn friends_among(db: &SqlitePool, me: i64, ids: Vec<i64>, limit: usize) -> Vec<i64> {
    let mut friends = Vec::new();
    for id in ids {
        if friends.len() >= limit {
            break;
        }
        if id != me && relation(db, me, id).await == Some("friend") {
            friends.push(id);
        }
    }
    friends
}

/// The text of a system message.
fn system(action: &str, users: Option<&[i64]>) -> String {
    match users {
        Some(users) => json!({ "action": action, "users": users }),
        None => json!({ "action": action }),
    }
    .to_string()
}

async fn create_group(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let me = conn.user_id;
    let others = usize::try_from(MAX_MEMBERS - 1).unwrap_or(0);
    let ids = friends_among(&state.db, me, id_list(msg, "userIds"), others).await;
    if ids.is_empty() {
        error(state, conn, "Grup için en az bir arkadaş seç.");
        return Ok(());
    }
    let forced = msg
        .get("forceGroup")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if ids.len() == 1 && !forced {
        if let Some(convo_id) = open_dm(state, me, ids[0]).await? {
            send_convo_updated(state, convo_id, me, true).await;
        }
        return Ok(());
    }
    let name = msg
        .get("name")
        .and_then(Value::as_str)
        .map(|name| clean(name, MAX_NAME))
        .filter(|name| !name.is_empty());
    let now = now_ms();
    let mut tx = state.db.begin().await?;
    let convo_id = sqlx::query(
        "INSERT INTO convos (kind, name, owner_id, last_activity, created_at) \
         VALUES ('group', ?, ?, ?, ?)",
    )
    .bind(&name)
    .bind(me)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    let mut everyone = vec![me];
    everyone.extend(&ids);
    for (seq, user) in (1_i64..).zip(&everyone) {
        sqlx::query("INSERT INTO convo_members (convo_id, user_id, joined_seq) VALUES (?, ?, ?)")
            .bind(convo_id)
            .bind(user)
            .bind(seq)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    post_message(
        state,
        convo_id,
        me,
        "system",
        &system("created", None),
        &json!([]),
        None,
    )
    .await;
    for member in everyone {
        send_convo_updated(state, convo_id, member, member == me).await;
    }
    Ok(())
}

/// The group the sender belongs to, named by `convoId`.
async fn group_of(state: &AppState, conn: &Conn, msg: &Value) -> Option<ConvoRow> {
    let convo_id = msg.get("convoId").and_then(Value::as_i64)?;
    require_member(&state.db, convo_id, conn.user_id)
        .await
        .filter(|convo| convo.kind == "group")
}

async fn group_add(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo) = group_of(state, conn, msg).await else {
        return Ok(());
    };
    let me = conn.user_id;
    let current = member_ids(&state.db, convo.id).await?;
    let candidates: Vec<i64> = id_list(msg, "userIds")
        .into_iter()
        .filter(|id| !current.contains(id))
        .collect();
    let room = usize::try_from(MAX_MEMBERS)
        .unwrap_or(0)
        .saturating_sub(current.len());
    let candidates = friends_among(&state.db, me, candidates, room).await;
    // Each insert checks the limit itself, and the new member's read
    // position is the last message at that moment.
    let mut added = Vec::new();
    let mut tx = state.db.begin().await?;
    for user in candidates {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO convo_members \
                 (convo_id, user_id, joined_seq, last_read_id, hidden) \
             SELECT ?1, ?2, COALESCE(MAX(joined_seq), 0) + 1, \
                 (SELECT COALESCE(MAX(id), 0) FROM messages WHERE convo_id = ?1), 0 \
             FROM convo_members WHERE convo_id = ?1 \
             HAVING COUNT(*) < ?4 AND SUM(user_id = ?3) > 0",
        )
        .bind(convo.id)
        .bind(user)
        .bind(me)
        .bind(MAX_MEMBERS)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 1 {
            added.push(user);
        }
    }
    tx.commit().await?;
    if added.is_empty() {
        return Ok(());
    }
    let posted = post_message(
        state,
        convo.id,
        me,
        "system",
        &system("added", Some(&added)),
        &json!([]),
        None,
    )
    .await;
    // The notice of their own arrival is not unread news to them.
    for user in &added {
        sqlx::query(
            "UPDATE convo_members SET last_read_id = MAX(last_read_id, ?) \
             WHERE convo_id = ? AND user_id = ?",
        )
        .bind(posted)
        .bind(convo.id)
        .bind(user)
        .execute(&state.db)
        .await?;
    }
    tell_members(state, convo.id).await
}

async fn group_leave(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo) = group_of(state, conn, msg).await else {
        return Ok(());
    };
    let me = conn.user_id;
    // Nobody is left to read a notice when the last member goes.
    if member_ids(&state.db, convo.id).await?.len() > 1 {
        post_message(
            state,
            convo.id,
            me,
            "system",
            &system("left", None),
            &json!([]),
            None,
        )
        .await;
    }
    let membership = state.call_membership_gate.lock().await;
    let mut tx = state.db.begin().await?;
    let left = sqlx::query("DELETE FROM convo_members WHERE convo_id = ? AND user_id = ?")
        .bind(convo.id)
        .bind(me)
        .execute(&mut *tx)
        .await?;
    if left.rows_affected() != 1 {
        return Ok(());
    }
    let rest: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM convo_members WHERE convo_id = ? ORDER BY joined_seq, user_id",
    )
    .bind(convo.id)
    .fetch_all(&mut *tx)
    .await?;
    match rest.first() {
        None => {
            sqlx::query("DELETE FROM convos WHERE id = ?")
                .bind(convo.id)
                .execute(&mut *tx)
                .await?;
        }
        Some(heir) => {
            sqlx::query("UPDATE convos SET owner_id = ? WHERE id = ? AND owner_id = ?")
                .bind(heir)
                .bind(convo.id)
                .bind(me)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    crate::calls::revoke_member(state, convo.id, me);
    drop(membership);
    state
        .hub
        .send_user(me, &json!({ "type": "convoRemoved", "convoId": convo.id }));
    for member in rest {
        send_convo_updated(state, convo.id, member, false).await;
    }
    Ok(())
}

async fn group_remove(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo) = group_of(state, conn, msg).await else {
        return Ok(());
    };
    let me = conn.user_id;
    let Some(user) = msg.get("userId").and_then(Value::as_i64) else {
        return Ok(());
    };
    if convo.owner_id != Some(me) || user == me {
        return Ok(());
    }
    if !member_ids(&state.db, convo.id).await?.contains(&user) {
        return Ok(());
    }
    post_message(
        state,
        convo.id,
        me,
        "system",
        &system("removed", Some(&[user])),
        &json!([]),
        None,
    )
    .await;
    // The owner is checked again by the statement itself.
    let membership = state.call_membership_gate.lock().await;
    let removed = sqlx::query(
        "DELETE FROM convo_members WHERE convo_id = ?1 AND user_id = ?2 \
         AND EXISTS (SELECT 1 FROM convos WHERE id = ?1 AND owner_id = ?3)",
    )
    .bind(convo.id)
    .bind(user)
    .bind(me)
    .execute(&state.db)
    .await?;
    if removed.rows_affected() != 1 {
        return Ok(());
    }
    crate::calls::revoke_member(state, convo.id, user);
    drop(membership);
    state.hub.send_user(
        user,
        &json!({ "type": "convoRemoved", "convoId": convo.id }),
    );
    tell_members(state, convo.id).await
}

async fn group_edit(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(convo) = group_of(state, conn, msg).await else {
        return Ok(());
    };
    // An absent name leaves the name alone; an empty one clears it.
    let name = match msg.get("name").and_then(Value::as_str) {
        Some(name) => Some(clean(name, MAX_NAME)).filter(|name| !name.is_empty()),
        None => convo.name.clone(),
    };
    // null removes the icon, an existing upload replaces it, anything else
    // keeps it.
    let icon = match msg.get("icon") {
        Some(Value::Null) => None,
        Some(Value::String(url)) if upload_exists(state, url) => Some(url.clone()),
        _ => convo.icon.clone(),
    };
    if name == convo.name && icon == convo.icon {
        return Ok(());
    }
    let changed = sqlx::query(
        "UPDATE convos SET name = ?, icon = ? WHERE id = ? AND name IS ? AND icon IS ?",
    )
    .bind(&name)
    .bind(&icon)
    .bind(convo.id)
    .bind(&convo.name)
    .bind(&convo.icon)
    .execute(&state.db)
    .await?;
    if changed.rows_affected() != 1 {
        return Ok(());
    }
    if name != convo.name {
        let text = json!({ "action": "renamed", "name": name }).to_string();
        post_message(
            state,
            convo.id,
            conn.user_id,
            "system",
            &text,
            &json!([]),
            None,
        )
        .await;
    }
    tell_members(state, convo.id).await
}
