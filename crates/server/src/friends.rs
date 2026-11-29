//! The friend messages of docs/PROTOCOL.md: `friendRequest`, `friendRespond`
//! and `friendRemove`. Every change is one statement on one row, so the
//! table's primary key and the statements' conditions decide races.

use crate::{
    accounts::{user_by_id, UserRow, USER_COLUMNS},
    admission::allow_action,
    app_state::AppState,
    convos::error,
    model::{public_user, user_json},
    now_ms,
    text::{clean, name_key},
    ws::Conn,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// The longest user name, in characters.
const MAX_NAME: usize = 24;
/// How often a request looks again after the row changed under it.
const ATTEMPTS: usize = 5;
/// The refusal when the user's action allowance is used up.
const TOO_FAST: &str = "Çok hızlı yapıyorsun, biraz bekle.";

/// Handles the friend messages; true when `kind` is one of them.
pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool {
    if !matches!(kind, "friendRequest" | "friendRespond" | "friendRemove") {
        return false;
    }
    if !allow_action(state, conn.user_id) {
        // A request is answered where the form waits for it.
        if kind == "friendRequest" {
            answer(state, conn, false, TOO_FAST);
        } else {
            error(state, conn, TOO_FAST);
        }
        return true;
    }
    let done = match kind {
        "friendRequest" => request(state, conn, msg).await,
        "friendRespond" => respond(state, conn, msg).await,
        "friendRemove" => remove(state, conn, msg).await,
        _ => return false,
    };
    if let Err(error) = done {
        tracing::error!(%error, "could not change a friendship");
    }
    true
}

/// How `me` stands to `other`: `friend`, `outgoing` (me asked) or `incoming`
/// (the other asked); None without a friendship row (or when the database
/// failed, after logging).
pub(crate) async fn relation(db: &SqlitePool, me: i64, other: i64) -> Option<&'static str> {
    let row: Result<Option<(String, i64)>, sqlx::Error> =
        sqlx::query_as("SELECT status, requester FROM friendships WHERE a = ? AND b = ?")
            .bind(me.min(other))
            .bind(me.max(other))
            .fetch_optional(db)
            .await;
    match row {
        Ok(row) => row.map(|(status, requester)| {
            if status == "accepted" {
                "friend"
            } else if requester == me {
                "outgoing"
            } else {
                "incoming"
            }
        }),
        Err(error) => {
            tracing::error!(%error, "could not read a friendship");
            None
        }
    }
}

/// What a request came to.
enum Outcome {
    Sent,
    Mutual,
    AlreadyFriends,
    AlreadySent,
}

async fn request(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(name) = msg.get("name").and_then(Value::as_str) else {
        return Ok(());
    };
    let key = name_key(&clean(name, MAX_NAME));
    let target: Option<UserRow> = if key.is_empty() {
        None
    } else {
        sqlx::query_as(&format!(
            "SELECT {USER_COLUMNS} FROM users WHERE users.name_key = ?"
        ))
        .bind(&key)
        .fetch_optional(&state.db)
        .await?
    };
    let Some(target) = target else {
        answer(state, conn, false, "Bu isimde bir kullanıcı bulunamadı.");
        return Ok(());
    };
    if target.id == conn.user_id {
        answer(
            state,
            conn,
            false,
            "Kendine arkadaşlık isteği gönderemezsin.",
        );
        return Ok(());
    }
    let Some(me) = user_by_id(&state.db, conn.user_id).await? else {
        return Ok(());
    };
    let (a, b) = (me.id.min(target.id), me.id.max(target.id));
    // Racing requests settle on the row: the first insert wins, and a
    // request that meets the other's pending row accepts it.
    let mut outcome = None;
    for _ in 0..ATTEMPTS {
        let accepted = sqlx::query(
            "UPDATE friendships SET status = 'accepted' \
             WHERE a = ? AND b = ? AND status = 'pending' AND requester = ?",
        )
        .bind(a)
        .bind(b)
        .bind(target.id)
        .execute(&state.db)
        .await?;
        if accepted.rows_affected() == 1 {
            outcome = Some(Outcome::Mutual);
            break;
        }
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO friendships (a, b, status, requester, created_at) \
             VALUES (?, ?, 'pending', ?, ?)",
        )
        .bind(a)
        .bind(b)
        .bind(me.id)
        .bind(now_ms())
        .execute(&state.db)
        .await?;
        if inserted.rows_affected() == 1 {
            outcome = Some(Outcome::Sent);
            break;
        }
        match relation(&state.db, me.id, target.id).await {
            Some("friend") => {
                outcome = Some(Outcome::AlreadyFriends);
                break;
            }
            Some("outgoing") => {
                outcome = Some(Outcome::AlreadySent);
                break;
            }
            // The row changed in between: look again.
            _ => {}
        }
    }
    let name = &target.name;
    match outcome {
        None => {}
        Some(Outcome::AlreadyFriends) => {
            answer(state, conn, false, &format!("{name} zaten arkadaşın."));
        }
        Some(Outcome::AlreadySent) => {
            answer(
                state,
                conn,
                false,
                &format!("{name} kullanıcısına zaten istek gönderdin."),
            );
        }
        Some(Outcome::Sent) => {
            answer(
                state,
                conn,
                true,
                &format!("{name} kullanıcısına arkadaşlık isteği gönderildi."),
            );
            tell(state, &me, &target, None, None).await;
            tell(state, &target, &me, Some(&me.name), None).await;
        }
        Some(Outcome::Mutual) => {
            answer(
                state,
                conn,
                true,
                &format!("{name} ile artık arkadaşsınız!"),
            );
            // The earlier requester hears who accepted.
            tell(state, &target, &me, None, Some(&me.name)).await;
            tell(state, &me, &target, None, None).await;
        }
    }
    Ok(())
}

async fn respond(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let (Some(other), Some(accept)) = (
        msg.get("userId").and_then(Value::as_i64),
        msg.get("accept").and_then(Value::as_bool),
    ) else {
        return Ok(());
    };
    let me = conn.user_id;
    let (a, b) = (me.min(other), me.max(other));
    if accept {
        // Only the receiver of a pending request can accept it.
        let accepted = sqlx::query(
            "UPDATE friendships SET status = 'accepted' \
             WHERE a = ? AND b = ? AND status = 'pending' AND requester = ?",
        )
        .bind(a)
        .bind(b)
        .bind(other)
        .execute(&state.db)
        .await?;
        if accepted.rows_affected() == 1 {
            let (Some(me_row), Some(other_row)) = (
                user_by_id(&state.db, me).await?,
                user_by_id(&state.db, other).await?,
            ) else {
                return Ok(());
            };
            tell(state, &other_row, &me_row, None, Some(&me_row.name)).await;
            tell(state, &me_row, &other_row, None, None).await;
        }
        return Ok(());
    }
    // Decline (receiver) or cancel (requester): only a pending row.
    let deleted =
        sqlx::query("DELETE FROM friendships WHERE a = ? AND b = ? AND status = 'pending'")
            .bind(a)
            .bind(b)
            .execute(&state.db)
            .await?;
    if deleted.rows_affected() == 1 {
        gone(state, me, other);
    }
    Ok(())
}

async fn remove(state: &AppState, conn: &Conn, msg: &Value) -> Result<(), sqlx::Error> {
    let Some(other) = msg.get("userId").and_then(Value::as_i64) else {
        return Ok(());
    };
    let me = conn.user_id;
    let deleted = sqlx::query("DELETE FROM friendships WHERE a = ? AND b = ?")
        .bind(me.min(other))
        .bind(me.max(other))
        .execute(&state.db)
        .await?;
    if deleted.rows_affected() == 1 {
        gone(state, me, other);
    }
    Ok(())
}

/// `friendResult` to the connection that asked.
fn answer(state: &AppState, conn: &Conn, ok: bool, message: &str) {
    let event = json!({ "type": "friendResult", "ok": ok, "message": message });
    state.hub.send_conn(conn.user_id, conn.id, &event);
}

/// `friendUpdate` to `to` about its current relation with `other`, with
/// `other` as `to` sees them. `from` (the requester's name) goes with a new
/// request, `accepted` (the accepter's name) with an acceptance.
async fn tell(
    state: &AppState,
    to: &UserRow,
    other: &UserRow,
    from: Option<&str>,
    accepted: Option<&str>,
) {
    // Gone again in the meantime: its removal sends its own update.
    let Some(relation) = relation(&state.db, to.id, other.id).await else {
        return;
    };
    let mut event = json!({
        "type": "friendUpdate",
        "userId": other.id,
        "relation": relation,
        // A pending side does not see the other's live status (R14).
        "user": if relation == "friend" {
            public_user(state, other, to.id)
        } else {
            user_json(other, "offline", "")
        },
    });
    if let Some(name) = from {
        event["from"] = json!(name);
    }
    if let Some(name) = accepted {
        event["accepted"] = json!(name);
    }
    state.hub.send_user(to.id, &event);
}

/// `friendUpdate` with relation null to both sides.
fn gone(state: &AppState, me: i64, other: i64) {
    for (to, about) in [(me, other), (other, me)] {
        let event = json!({ "type": "friendUpdate", "userId": about, "relation": null });
        state.hub.send_user(to, &event);
    }
}
