//! `GET /ws` (docs/PROTOCOL.md "WebSocket"): authentication, `init`, the
//! keepalive and the dispatch of client messages.

use super::*;
use crate::{
    accounts::{user_by_token, UserRow},
    convos, friends,
    hub::ConnId,
    messages,
    model::{
        broadcast_connection_change, convo_ids_of, presence_user_ids, public_convo, public_user,
        related_user_ids, seen_user, users_by_ids,
    },
    profile,
};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use serde_json::{json, Value};

/// The largest frame a client may send.
const MAX_FRAME: usize = 256 * 1024;
/// How long a close frame may take to leave a socket nobody reads.
const CLOSE_GRACE: Duration = Duration::from_secs(1);

const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_POLICY: u16 = 1008;
const CLOSE_UNKNOWN_TOKEN: u16 = 4001;

/// The most open connections one user may have (R17).
const MAX_CONNECTIONS: usize = 8;

/// One live connection, as the message handlers see it.
pub(crate) struct Conn {
    pub(crate) id: ConnId,
    pub(crate) user_id: i64,
    /// When this connection sent its messages (the send limit counts them).
    pub(crate) sent: Mutex<VecDeque<Instant>>,
}

pub(crate) async fn upgrade(State(state): State<AppState>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |socket| connection(state, socket))
}

async fn connection(state: AppState, mut socket: WebSocket) {
    let user = match authenticate(&state, &mut socket).await {
        Ok(user) => user,
        Err(code) => {
            close(&mut socket, code).await;
            return;
        }
    };
    let close_code = run(&state, &mut socket, user).await;
    if let Some(code) = close_code {
        close(&mut socket, code).await;
    }
}

/// Reads the first frame and looks up its token; the error is the close code.
async fn authenticate(state: &AppState, socket: &mut WebSocket) -> Result<UserRow, u16> {
    let frame = tokio::time::timeout(state.keepalive.auth, async {
        loop {
            match socket.recv().await {
                Some(Ok(Message::Text(text))) => return Some(text),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    })
    .await;
    let token = frame
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("auth"))
        .and_then(|frame| {
            frame
                .get("token")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .ok_or(CLOSE_POLICY)?;
    user_by_token(&state.db, &token)
        .await
        .ok_or(CLOSE_UNKNOWN_TOKEN)
}

/// Sends a close frame and gives the peer a moment to answer it.
async fn close(socket: &mut WebSocket, code: u16) {
    let frame = Message::Close(Some(CloseFrame {
        code,
        reason: "".into(),
    }));
    let _ = tokio::time::timeout(CLOSE_GRACE, async {
        if socket.send(frame).await.is_ok() {
            while let Some(Ok(_)) = socket.recv().await {}
        }
    })
    .await;
}

/// Unregisters the connection when dropped, on every way out of `run`, and
/// tells the others when what they see of the user changed.
struct Registration {
    state: AppState,
    user_id: i64,
    conn: ConnId,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let hub = &self.state.hub;
        let was_idle = hub.is_idle(self.user_id);
        let last = hub.unregister(self.user_id, self.conn);
        calls::disconnect(&self.state, self.user_id, self.conn);
        if last || hub.is_idle(self.user_id) != was_idle {
            let state = self.state.clone();
            let user_id = self.user_id;
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move { broadcast_connection_change(&state, user_id).await });
            }
        }
    }
}

/// Serves an authenticated connection; the close code to send when the
/// server ends it, None when the client did. A user who already has
/// `MAX_CONNECTIONS` gets 1008 before `init`.
async fn run(state: &AppState, socket: &mut WebSocket, user: UserRow) -> Option<u16> {
    let keepalive = state.keepalive;
    // What others see changes when this is the first connection, or when
    // every other connection was idle.
    let visible_change = !state.hub.is_online(user.id) || state.hub.is_idle(user.id);
    let Some((id, mut queue)) = state.hub.try_register(user.id, MAX_CONNECTIONS) else {
        return Some(CLOSE_POLICY);
    };
    let registration = Registration {
        state: state.clone(),
        user_id: user.id,
        conn: id,
    };
    let conn = Conn {
        id,
        user_id: user.id,
        sent: Mutex::new(VecDeque::new()),
    };
    let init = init_event(state, &user).await;
    if !send(socket, Message::Text(init.to_string()), keepalive.timeout).await {
        return None;
    }
    if visible_change {
        broadcast_connection_change(state, user.id).await;
    }

    let mut ping = tokio::time::interval(keepalive.interval);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping.tick().await;
    let mut last_heard = tokio::time::Instant::now();
    let close_code = loop {
        tokio::select! {
            frame = socket.recv() => match frame {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break None,
                Some(Ok(message)) => {
                    last_heard = tokio::time::Instant::now();
                    if let Message::Text(text) = message {
                        dispatch(state, &conn, &text).await;
                    }
                }
            },
            event = queue.recv() => match event {
                Some(text) => {
                    if !send(socket, Message::Text(text), keepalive.timeout).await {
                        break None;
                    }
                }
                // The hub dropped this connection: its queue was full.
                None => break Some(CLOSE_GOING_AWAY),
            },
            _ = ping.tick() => {
                if !send(socket, Message::Ping(Vec::new()), keepalive.timeout).await {
                    break None;
                }
            }
            _ = tokio::time::sleep_until(last_heard + keepalive.timeout) => {
                break Some(CLOSE_GOING_AWAY);
            }
        }
    };
    drop(registration);
    close_code
}

/// Sends a frame, giving up after `limit`: a client that stops reading ends
/// up here with a full socket buffer.
async fn send(socket: &mut WebSocket, message: Message, limit: Duration) -> bool {
    tokio::time::timeout(limit, socket.send(message))
        .await
        .is_ok_and(|sent| sent.is_ok())
}

/// Routes one client frame to the handler of its `type`; anything that is
/// not a JSON object with a known type is ignored.
async fn dispatch(state: &AppState, conn: &Conn, text: &str) {
    let Ok(msg) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(kind) = msg.get("type").and_then(Value::as_str) else {
        return;
    };
    if profile::handle(state, conn, kind, &msg).await {
        return;
    }
    if friends::handle(state, conn, kind, &msg).await {
        return;
    }
    if convos::handle(state, conn, kind, &msg).await {
        return;
    }
    if !calls::handle(state, conn, kind, &msg).await {
        messages::handle(state, conn, kind, &msg).await;
    }
}

/// `init {me, users, friends, convos, iceServers}`.
async fn init_event(state: &AppState, user: &UserRow) -> Value {
    let presence = presence_user_ids(&state.db, user.id).await;
    let users: Vec<Value> = users_by_ids(&state.db, &related_user_ids(&state.db, user.id).await)
        .await
        .iter()
        .map(|row| seen_user(state, row, user.id, presence.contains(&row.id)))
        .collect();
    let mut convos = Vec::new();
    for convo_id in convo_ids_of(&state.db, user.id).await {
        convos.extend(public_convo(state, convo_id, user.id).await);
    }
    json!({
        "type": "init",
        "me": public_user(state, user, user.id),
        "users": users,
        "friends": friends_of(state, user.id).await,
        "convos": convos,
        "iceServers": [],
    })
}

/// `[{userId, relation, since}]` for every friendship row of the user.
async fn friends_of(state: &AppState, user_id: i64) -> Vec<Value> {
    let rows: Vec<(i64, i64, String, i64, i64)> = sqlx::query_as(
        "SELECT a, b, status, requester, created_at FROM friendships WHERE a = ?1 OR b = ?1 \
         ORDER BY created_at, a, b",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_else(|error| {
        tracing::error!(%error, "could not load friendships");
        Vec::new()
    });
    rows.into_iter()
        .map(|(a, b, status, requester, since)| {
            let relation = if status == "accepted" {
                "friend"
            } else if requester == user_id {
                "outgoing"
            } else {
                "incoming"
            };
            json!({
                "userId": if a == user_id { b } else { a },
                "relation": relation,
                "since": since,
            })
        })
        .collect()
}
