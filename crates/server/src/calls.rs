//! In-memory call room state.

use std::collections::{hash_map::Entry, HashMap, HashSet};

use serde_json::{json, Value};

use crate::{admission::allow_action, convos, friends, now_ms, ws::Conn, AppState};

pub(crate) struct Room {
    capacity: usize,
    connections: HashMap<i64, u64>,
    media: HashMap<i64, MediaState>,
    seats: HashMap<i64, usize>,
    invited: HashSet<i64>,
    id: String,
    caller: i64,
    started_at: i64,
    members: Vec<i64>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
struct MediaState {
    muted: bool,
    deafened: bool,
    speaking: bool,
    camera: bool,
    screen: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum JoinError {
    Full,
    OtherConnection,
}

impl Room {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            connections: HashMap::new(),
            media: HashMap::new(),
            seats: HashMap::new(),
            invited: HashSet::new(),
            id: uuid::Uuid::new_v4().to_string(),
            caller: 0,
            started_at: now_ms(),
            members: Vec::new(),
        }
    }

    pub(crate) fn join(&mut self, user_id: i64, connection: u64) -> Result<(), JoinError> {
        let full = self.connections.len() >= self.capacity;
        match self.connections.entry(user_id) {
            Entry::Occupied(entry) if *entry.get() == connection => Ok(()),
            Entry::Occupied(_) => Err(JoinError::OtherConnection),
            Entry::Vacant(_) if full => Err(JoinError::Full),
            Entry::Vacant(entry) => {
                let seat = (0..self.capacity)
                    .find(|available| !self.seats.values().any(|used| used == available))
                    .ok_or(JoinError::Full)?;
                self.seats.insert(user_id, seat);
                entry.insert(connection);
                Ok(())
            }
        }
    }

    pub(crate) fn leave(&mut self, user_id: i64, connection: u64) -> bool {
        if self.connections.get(&user_id) != Some(&connection) {
            return false;
        }
        self.connections.remove(&user_id);
        self.media.remove(&user_id);
        self.seats.remove(&user_id);
        true
    }

    fn update_media(&mut self, user: i64, connection: u64, msg: &Value) -> bool {
        if self.connections.get(&user) != Some(&connection) {
            return false;
        }
        let media = self.media.entry(user).or_default();
        let previous = *media;
        media.camera = msg
            .get("camera")
            .and_then(Value::as_bool)
            .unwrap_or(media.camera);
        media.screen = msg
            .get("screen")
            .and_then(Value::as_bool)
            .unwrap_or(media.screen);
        media.muted = msg
            .get("muted")
            .and_then(Value::as_bool)
            .unwrap_or(media.muted);
        media.deafened = msg
            .get("deafened")
            .and_then(Value::as_bool)
            .unwrap_or(media.deafened);
        media.speaking = !media.muted
            && msg
                .get("speaking")
                .and_then(Value::as_bool)
                .unwrap_or(media.speaking);
        *media != previous
    }
}

fn snapshot(room: &Room) -> Value {
    let mut users: Vec<_> = room.connections.keys().copied().collect();
    users.sort_unstable();
    let participants: Vec<_> = users
        .into_iter()
        .map(|id| {
            let media = room.media.get(&id).copied().unwrap_or_default();
            json!({"userId": id, "seat": room.seats[&id], "camera": media.camera, "screen": media.screen, "muted": media.muted, "deafened": media.deafened, "speaking": media.speaking})
        })
        .collect();
    if participants.is_empty() {
        Value::Null
    } else {
        json!({"id": room.id, "startedAt": room.started_at, "callerId": room.caller, "participants": participants})
    }
}

pub(crate) fn active_call(state: &AppState, convo_id: i64) -> Value {
    state
        .calls
        .lock()
        .ok()
        .and_then(|rooms| rooms.get(&convo_id).map(snapshot))
        .unwrap_or(Value::Null)
}

fn publish(state: &AppState, convo_id: i64, room: &Room) {
    let event = json!({"type": "callUpdated", "convoId": convo_id, "call": snapshot(room)});
    for &id in &room.members {
        state.hub.send_user(id, &event);
    }
}

pub(crate) fn disconnect(state: &AppState, user_id: i64, connection: u64) {
    if let Some(media) = &state.call_media {
        media.remove(connection);
    }
    if let Ok(mut rooms) = state.calls.lock() {
        rooms.retain(|&id, room| {
            if room.leave(user_id, connection) {
                publish(state, id, room);
                if room.connections.is_empty() {
                    record_end(state, id, room);
                }
            }
            !room.connections.is_empty()
        });
    }
}

pub(crate) fn revoke_member(state: &AppState, convo_id: i64, user_id: i64) {
    let Ok(mut rooms) = state.calls.lock() else {
        return;
    };
    let Some(room) = rooms.get_mut(&convo_id) else {
        return;
    };
    room.members.retain(|&member| member != user_id);
    room.invited.remove(&user_id);
    let Some(connection) = room.connections.get(&user_id).copied() else {
        return;
    };
    room.leave(user_id, connection);
    if let Some(media) = &state.call_media {
        media.remove(connection);
    }
    publish(state, convo_id, room);
    if room.connections.is_empty() {
        if !room.members.is_empty() {
            record_end(state, convo_id, room);
        }
        rooms.remove(&convo_id);
    }
}

fn record_end(state: &AppState, convo_id: i64, room: &Room) {
    let state = state.clone();
    let caller = room.caller;
    let duration = now_ms().saturating_sub(room.started_at).max(0) / 1000;
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        let text = json!({"ended": true, "duration": duration}).to_string();
        crate::messages::post_message(&state, convo_id, caller, "call", &text, &json!([]), None)
            .await;
    });
}

async fn handle_offer(state: &AppState, conn: &Conn, msg: &Value) {
    let (Some(convo_id), Some(call_id), Some(revision), Some(sdp)) = (
        msg["convoId"].as_i64(),
        msg["callId"].as_str(),
        msg["revision"].as_u64(),
        msg["sdp"].as_str(),
    ) else {
        return;
    };
    if sdp.len() > 128 * 1024 || !allow_action(state, conn.user_id) {
        return;
    }
    let _membership = state.call_membership_gate.lock().await;
    let seat = state.calls.lock().ok().and_then(|rooms| {
        let room = rooms.get(&convo_id)?;
        if room.id != call_id || room.connections.get(&conn.user_id) != Some(&conn.id) {
            return None;
        }
        room.seats.get(&conn.user_id).copied()
    });
    let Some(seat) = seat else {
        return;
    };
    let Some(media) = &state.call_media else {
        convos::error(state, conn, "Bu sunucuda çağrı medyası yapılandırılmamış.");
        return;
    };
    match tokio::time::timeout(std::time::Duration::from_secs(2), media.offer(conn.id, seat, call_id.to_owned(), sdp.to_owned())).await {
        Ok(Ok(answer)) => state.hub.send_conn(conn.user_id, conn.id, &json!({
            "type": "callAnswer", "convoId": convo_id, "callId": call_id, "revision": revision, "sdp": answer
        })),
        _ => convos::error(state, conn, "Çağrı medya bağlantısı kurulamadı."),
    }
}

pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool {
    if matches!(kind, "callSubscribe" | "callSubscriptionAnswer") {
        sync_subscription(state, conn, kind, msg).await;
        return true;
    }
    if kind == "callOffer" {
        handle_offer(state, conn, msg).await;
        return true;
    }
    if !matches!(
        kind,
        "callStart" | "callAccept" | "callReject" | "callJoin" | "callLeave" | "callMediaState"
    ) {
        return false;
    }
    let Some(id) = msg.get("convoId").and_then(Value::as_i64) else {
        return true;
    };
    if kind == "callMediaState" {
        let key = format!("call-media:{}", conn.user_id);
        if !crate::admission::allow_rate(state, &key, 10, std::time::Duration::from_secs(1)) {
            return true;
        }
    } else if !allow_action(state, conn.user_id) {
        convos::error(state, conn, "Çok hızlı yapıyorsun, biraz bekle.");
        return true;
    }
    let _membership = state.call_membership_gate.lock().await;
    let Some(convo) = convos::require_member(&state.db, id, conn.user_id).await else {
        return true;
    };
    let Ok(members) = convos::member_ids(&state.db, id).await else {
        return true;
    };
    if !members.contains(&conn.user_id) {
        return true;
    }
    if convo.kind == "dm" && kind != "callLeave" {
        let Some(other) = members.iter().copied().find(|&user| user != conn.user_id) else {
            return true;
        };
        if friends::relation(&state.db, conn.user_id, other).await != Some("friend") {
            return true;
        }
    }
    let Ok(mut rooms) = state.calls.lock() else {
        return true;
    };
    if matches!(kind, "callStart" | "callJoin" | "callAccept")
        && rooms
            .iter()
            .any(|(&other, room)| other != id && room.connections.contains_key(&conn.user_id))
    {
        convos::error(
            state,
            conn,
            "Başka bir görüşmedesin. Önce o görüşmeden ayrıl.",
        );
        return true;
    }
    let starting = kind == "callStart" && !rooms.contains_key(&id);
    if starting {
        let mut room = Room::new(if convo.kind == "dm" { 2 } else { 10 });
        room.caller = conn.user_id;
        room.invited.extend(
            members
                .iter()
                .copied()
                .filter(|&member| member != conn.user_id),
        );
        rooms.insert(id, room);
    }
    let Some(room) = rooms.get_mut(&id) else {
        return true;
    };
    if !starting && msg.get("callId").and_then(Value::as_str) != Some(room.id.as_str()) {
        return true;
    }
    room.members = members;
    if kind == "callMediaState" {
        if room.update_media(conn.user_id, conn.id, msg) {
            publish(state, id, room);
        }
        return true;
    }
    if kind == "callReject" {
        if room.invited.remove(&conn.user_id) {
            state.hub.send_user(
                conn.user_id,
                &json!({"type": "callRingDismissed", "convoId": id, "callId": room.id}),
            );
        }
        return true;
    }
    if kind == "callAccept" && !room.invited.contains(&conn.user_id) {
        return true;
    }
    if kind == "callLeave" {
        if !room.leave(conn.user_id, conn.id) {
            return true;
        }
        if let Some(media) = &state.call_media {
            media.remove(conn.id);
        }
    } else if room.join(conn.user_id, conn.id).is_err() {
        convos::error(
            state,
            conn,
            "Bu çağrıya katılamadın. Çağrı dolu veya başka bir cihazdan bağlısın.",
        );
        return true;
    }
    if kind != "callLeave" && room.invited.remove(&conn.user_id) {
        state.hub.send_user(
            conn.user_id,
            &json!({"type": "callRingDismissed", "convoId": id, "callId": room.id}),
        );
    }
    publish(state, id, room);
    if starting {
        let ring =
            json!({"type": "callRing", "convoId": id, "callId": room.id, "callerId": conn.user_id});
        for &member in &room.members {
            if member != conn.user_id {
                state.hub.send_user(member, &ring);
            }
        }
    }
    if room.connections.is_empty() {
        record_end(state, id, room);
        rooms.remove(&id);
    }
    true
}

async fn sync_subscription(state: &AppState, conn: &Conn, kind: &str, msg: &Value) {
    use str0m::media::{MediaKind, Mid};
    let (Some(convo), Some(call), Some(revision), Some(worker)) = (
        msg["convoId"].as_i64(),
        msg["callId"].as_str(),
        msg["revision"].as_u64(),
        state.call_media.as_ref(),
    ) else {
        return;
    };
    if !crate::admission::allow_rate(
        state,
        &format!("call-sub:{}", conn.id),
        50,
        std::time::Duration::from_secs(1),
    ) {
        return;
    }
    let tracks = {
        let Ok(rooms) = state.calls.lock() else {
            return;
        };
        let Some(room) = rooms.get(&convo) else {
            return;
        };
        if room.id != call || room.connections.get(&conn.user_id) != Some(&conn.id) {
            return;
        }
        let mut tracks = Vec::new();
        for (&user, &seat) in &room.seats {
            if user == conn.user_id {
                continue;
            }
            let media = room.media.get(&user).copied().unwrap_or_default();
            for (source, publisher_mid, kind, enabled) in [
                ("microphone", "0", MediaKind::Audio, true),
                ("camera", "1", MediaKind::Video, media.camera),
                ("screen", "2", MediaKind::Video, media.screen),
            ] {
                if enabled {
                    if let Some(mid) = crate::call_media::output_mid(
                        seat,
                        room.seats[&conn.user_id],
                        Mid::from(publisher_mid),
                        kind,
                    ) {
                        tracks.push((mid, user, source));
                    }
                }
            }
        }
        tracks
    };
    let mut event = json!({"convoId":convo,"callId":call,"revision":revision});
    if kind == "callSubscribe" {
        let mids = tracks.iter().map(|entry| entry.0).collect();
        match worker
            .subscribe(conn.id, call.to_owned(), mids, revision)
            .await
        {
            Ok(offer) => {
                event["type"] = "callSubscriptionOffer".into();
                event["sdp"] = json!(offer);
                event["tracks"] = Value::Array(tracks.into_iter().map(|(mid,user,source)| json!({"mid":mid.to_string(), "userId":user, "source":source})).collect());
            }
            Err(_) => event["type"] = "callSubscriptionFailed".into(),
        }
    } else {
        let Some(sdp) = msg["sdp"].as_str().filter(|v| v.len() <= 128 * 1024) else {
            return;
        };
        event["type"] = if worker
            .answer(conn.id, call.to_owned(), revision, sdp.to_owned())
            .await
        {
            "callSubscriptionReady"
        } else {
            "callSubscriptionFailed"
        }
        .into();
    }
    state.hub.send_conn(conn.user_id, conn.id, &event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_state_is_owned_by_the_joining_connection_and_mute_clears_speaking() {
        let mut room = Room::new(2);
        assert_eq!(room.join(7, 42), Ok(()));
        assert!(!room.update_media(7, 43, &json!({"speaking": true})));
        assert!(room.update_media(7, 42, &json!({"speaking": true})));
        assert!(room.update_media(7, 42, &json!({"muted": true, "speaking": true})));
        assert_eq!(snapshot(&room)["participants"][0]["speaking"], false);
        assert!(!room.update_media(7, 42, &json!({"speaking": true})));
        assert!(room.leave(7, 42));
        assert_eq!(room.join(7, 43), Ok(()));
        assert_eq!(snapshot(&room)["participants"][0]["muted"], false);
    }

    #[test]
    fn snapshot_is_null_when_empty_and_excludes_connection_ids() {
        let mut room = Room::new(2);
        assert_eq!(snapshot(&room), Value::Null);
        assert_eq!(room.join(7, 42), Ok(()));
        assert_eq!(
            snapshot(&room)["participants"],
            json!([
                {"userId": 7, "seat": 0, "camera": false, "screen": false, "muted": false, "deafened": false, "speaking": false}
            ])
        );
        assert!(room.leave(7, 42));
        assert_eq!(snapshot(&room), Value::Null);
    }

    #[test]
    fn capacity_counts_users_and_a_second_socket_cannot_take_over() {
        let mut room = Room::new(2);
        assert_eq!(room.join(1, 11), Ok(()));
        assert_eq!(room.join(1, 11), Ok(()));
        assert_eq!(room.join(1, 12), Err(JoinError::OtherConnection));
        assert_eq!(room.join(2, 21), Ok(()));
        assert_eq!(room.join(3, 31), Err(JoinError::Full));
        assert!(!room.leave(1, 12));
        assert!(room.leave(1, 11));
        assert_eq!(room.join(3, 31), Ok(()));
        assert_eq!(room.seats[&2], 1);
        assert_eq!(room.seats[&3], 0);
    }

    #[test]
    fn group_admits_at_most_ten_participants() {
        let mut room = Room::new(10);
        for id in 1..=10 {
            assert_eq!(room.join(id, id as u64), Ok(()));
        }
        assert_eq!(room.join(11, 11), Err(JoinError::Full));
    }
}
