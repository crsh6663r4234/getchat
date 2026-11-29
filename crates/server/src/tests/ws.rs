//! The WebSocket (docs/PROTOCOL.md "WebSocket"): authentication, `init`,
//! presence, and the profile messages.

use super::*;
use crate::text::name_key;
use std::collections::BTreeSet;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The next `userUpdated` about user `id` for which `wanted` holds.
async fn user_update(socket: &mut TestSocket, id: i64, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let event = socket.next_event("userUpdated").await;
        if event["user"]["id"] == id && wanted(&event["user"]) {
            return event["user"].clone();
        }
    }
}

async fn status_of(socket: &mut TestSocket, id: i64, status: &str) -> Value {
    user_update(socket, id, |user| user["status"] == status).await
}

/// Waits until every update caused by `first` and `second` connecting has
/// reached `watcher`. Each connection announces itself before it reads
/// anything, so a custom status sent through it arrives after that
/// announcement; after both markers no late "online" is still on its way.
async fn settle(
    watcher: &mut TestSocket,
    id: i64,
    first: &mut TestSocket,
    second: &mut TestSocket,
) {
    for (socket, marker) in [(first, "settle-1"), (second, "settle-2")] {
        socket
            .send(json!({ "type": "setStatus", "customStatus": marker }))
            .await;
        user_update(watcher, id, |user| user["customStatus"] == marker).await;
    }
}

/// Waits until the hub no longer lists `id` as online.
async fn wait_offline(server: &TestServer, id: i64) {
    for _ in 0..100 {
        if !server.state().hub.is_online(id) {
            return;
        }
        tokio::time::sleep(ms(40)).await;
    }
    panic!("user {id} stayed registered in the hub");
}

#[tokio::test]
async fn ws_without_auth_frame_closes_1008() {
    let server = TestServer::start_with(|state| state.keepalive.auth = ms(300)).await;
    let mut socket = server.ws_raw().await;
    assert_eq!(socket.close_code().await, Some(1008));
}

#[tokio::test]
async fn ws_with_malformed_first_frame_closes_1008() {
    let server = TestServer::start().await;
    for frame in [
        "not json".to_owned(),
        json!({ "type": "hello" }).to_string(),
        json!({ "type": "auth" }).to_string(),
        json!({ "type": "auth", "token": 7 }).to_string(),
    ] {
        let mut socket = server.ws_raw().await;
        socket.send_text(frame.clone()).await;
        assert_eq!(socket.close_code().await, Some(1008), "{frame}");
    }
}

#[tokio::test]
async fn ws_with_unknown_token_closes_4001() {
    let server = TestServer::start().await;
    let mut socket = server.ws("0123456789abcdef").await;
    assert_eq!(socket.close_code().await, Some(4001));
}

#[tokio::test]
async fn init_contains_only_related_users() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (_, b) = server.register("Berk").await;
    let (_, c) = server.register("Cem").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket = server.ws(&token_a).await;
    let init = socket.next_event("init").await;
    let ids: BTreeSet<i64> = init["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|user| user["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, BTreeSet::from([a, b]), "{init}");
    assert!(!ids.contains(&c));
    assert_eq!(init["me"]["id"], a);
    assert_eq!(init["me"]["status"], "online");
    assert_eq!(init["friends"].as_array().unwrap().len(), 1);
    assert_eq!(init["friends"][0]["userId"], b);
    assert_eq!(init["friends"][0]["relation"], "friend");
    assert_eq!(init["convos"], json!([]));
    assert_eq!(init["iceServers"], json!([]));
    // B is not connected, so A sees B offline.
    let b_view = init["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["id"] == b)
        .unwrap();
    assert_eq!(b_view["status"], "offline");
}

#[tokio::test]
async fn init_tells_pending_requests_apart() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (_, b) = server.register("Berk").await;
    let (_, c) = server.register("Cem").await;
    server.insert_friendship(a, b, "pending").await;
    server.insert_friendship(c, a, "pending").await;
    let mut socket = server.ws(&token_a).await;
    let init = socket.next_event("init").await;
    let relation = |id: i64| {
        init["friends"]
            .as_array()
            .unwrap()
            .iter()
            .find(|friend| friend["userId"] == id)
            .unwrap()["relation"]
            .clone()
    };
    assert_eq!(relation(b), "outgoing");
    assert_eq!(relation(c), "incoming");
}

#[tokio::test]
async fn presence_with_two_connections() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    // B's own "went online" update, which can arrive after A's: drained
    // here so that the quiet window below only hears about A.
    user_update(&mut socket_b, b, |_| true).await;
    let mut first = server.ws(&token_a).await;
    first.next_event("init").await;
    status_of(&mut socket_b, a, "online").await;

    let mut second = server.ws(&token_a).await;
    second.next_event("init").await;
    first.close().await;
    socket_b.no_event("userUpdated", 400).await;
    assert!(server.state().hub.is_online(a));

    second.close().await;
    status_of(&mut socket_b, a, "offline").await;
    assert!(!server.state().hub.is_online(a));
}

#[tokio::test]
async fn invisible_looks_offline_and_hides_custom_status() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    let mut socket_a = server.ws(&token_a).await;
    socket_a.next_event("init").await;
    status_of(&mut socket_b, a, "online").await;

    socket_a
        .send(json!({ "type": "setStatus", "status": "invisible", "customStatus": "Toplantıda" }))
        .await;
    let seen = status_of(&mut socket_b, a, "offline").await;
    assert_eq!(seen["customStatus"], "");
    let own = status_of(&mut socket_a, a, "invisible").await;
    assert_eq!(own["customStatus"], "Toplantıda");

    // Visible again: the text comes back for B.
    socket_a
        .send(json!({ "type": "setStatus", "status": "dnd" }))
        .await;
    let seen = status_of(&mut socket_b, a, "dnd").await;
    assert_eq!(seen["customStatus"], "Toplantıda");
}

#[tokio::test]
async fn set_status_validates_and_cleans() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let mut socket = server.ws(&token_a).await;
    socket.next_event("init").await;
    let long = format!("  {}\u{7} ", "x".repeat(100));
    socket
        .send(json!({ "type": "setStatus", "status": "bogus", "customStatus": long }))
        .await;
    let user = user_update(&mut socket, a, |user| user["customStatus"] != "").await;
    assert_eq!(user["status"], "online");
    assert_eq!(user["customStatus"], "x".repeat(80));
}

#[tokio::test]
async fn idle_needs_every_connection_idle() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    // B's own "went online" update, which can arrive after A's: drained
    // here so that the quiet window below only hears about A.
    user_update(&mut socket_b, b, |_| true).await;
    let mut first = server.ws(&token_a).await;
    first.next_event("init").await;
    let mut second = server.ws(&token_a).await;
    second.next_event("init").await;
    status_of(&mut socket_b, a, "online").await;
    settle(&mut socket_b, a, &mut first, &mut second).await;

    first.send(json!({ "type": "idle", "idle": true })).await;
    socket_b.no_event("userUpdated", 400).await;
    second.send(json!({ "type": "idle", "idle": true })).await;
    status_of(&mut socket_b, a, "idle").await;
    first.send(json!({ "type": "idle", "idle": false })).await;
    status_of(&mut socket_b, a, "online").await;
}

#[tokio::test]
async fn idle_shows_only_for_the_online_preference() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    let mut socket_a = server.ws(&token_a).await;
    socket_a.next_event("init").await;
    socket_a
        .send(json!({ "type": "setStatus", "status": "dnd" }))
        .await;
    status_of(&mut socket_b, a, "dnd").await;
    socket_a.send(json!({ "type": "idle", "idle": true })).await;
    // Whatever B hears about A meanwhile, A stays dnd.
    socket_a
        .send(json!({ "type": "setStatus", "customStatus": "marker" }))
        .await;
    let seen = user_update(&mut socket_b, a, |user| user["customStatus"] == "marker").await;
    assert_eq!(seen["status"], "dnd");
}

#[tokio::test]
async fn closing_the_busy_connection_makes_the_user_idle() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    // B's own "went online" update, which can arrive after A's: drained
    // here so that the quiet window below only hears about A.
    user_update(&mut socket_b, b, |_| true).await;
    let mut first = server.ws(&token_a).await;
    first.next_event("init").await;
    let mut second = server.ws(&token_a).await;
    second.next_event("init").await;
    status_of(&mut socket_b, a, "online").await;
    settle(&mut socket_b, a, &mut first, &mut second).await;
    first.send(json!({ "type": "idle", "idle": true })).await;
    socket_b.no_event("userUpdated", 300).await;
    second.close().await;
    status_of(&mut socket_b, a, "idle").await;
}

#[tokio::test]
async fn update_profile_validates_color_avatar_about() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let mut socket = server.ws(&token_a).await;
    socket.next_event("init").await;
    // The user's own "went online" update.
    user_update(&mut socket, a, |_| true).await;
    let db = server.state().db.clone();
    let stored = |column: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>(&format!(
                "SELECT {column} FROM users WHERE id = ?"
            ))
            .bind(a)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    let color_before = stored("color").await;

    let missing = format!("/uploads/{}.png", "a".repeat(32));
    socket
        .send(json!({ "type": "updateProfile", "color": "red", "avatar": missing }))
        .await;
    socket
        .send(json!({ "type": "updateProfile", "avatar": "https://example.com/x.png" }))
        .await;
    socket.no_event("userUpdated", 400).await;
    assert_eq!(stored("color").await, color_before);
    assert_eq!(stored("avatar").await, None);

    // An upload that exists is accepted.
    let name = format!("{}.png", "b".repeat(32));
    std::fs::create_dir_all(server.attachment_dir()).unwrap();
    std::fs::write(server.attachment_dir().join(&name), b"png").unwrap();
    let url = format!("/uploads/{name}");
    socket
        .send(json!({ "type": "updateProfile", "color": "#AABBCC", "avatar": url }))
        .await;
    let user = user_update(&mut socket, a, |user| user["avatar"] == url.as_str()).await;
    assert_eq!(user["color"], "#AABBCC");

    // null clears it.
    socket
        .send(json!({ "type": "updateProfile", "avatar": null }))
        .await;
    let user = user_update(&mut socket, a, |user| user["avatar"].is_null()).await;
    assert_eq!(user["color"], "#AABBCC");

    // about is cleaned and cut to 190 characters.
    let about = format!("  {}ş\u{1} ", "ö".repeat(300));
    socket
        .send(json!({ "type": "updateProfile", "about": about }))
        .await;
    let user = user_update(&mut socket, a, |user| user["about"] != "").await;
    assert_eq!(user["about"], "ö".repeat(190));
}

#[tokio::test]
async fn unrelated_users_get_no_user_events() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    let (token_c, c) = server.register("Cem").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_c = server.ws(&token_c).await;
    socket_c.next_event("init").await;
    // C's own "went online" update is the only one C gets.
    user_update(&mut socket_c, c, |_| true).await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    let mut socket_a = server.ws(&token_a).await;
    socket_a.next_event("init").await;
    status_of(&mut socket_b, a, "online").await;
    socket_a
        .send(json!({ "type": "setStatus", "status": "dnd", "customStatus": "x" }))
        .await;
    socket_a
        .send(json!({ "type": "updateProfile", "about": "merhaba" }))
        .await;
    status_of(&mut socket_b, a, "dnd").await;
    socket_a.close().await;
    status_of(&mut socket_b, a, "offline").await;
    socket_c.no_event("userUpdated", 400).await;
}

#[tokio::test]
async fn silent_connection_is_closed() {
    let server = TestServer::start_with(|state| {
        state.keepalive.interval = ms(100);
        state.keepalive.timeout = ms(500);
    })
    .await;
    let (token, id) = server.register("Ayse").await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    assert!(server.state().hub.is_online(id));
    // From here the client never reads, so it never answers a ping.
    tokio::time::sleep(ms(1200)).await;
    assert!(!server.state().hub.is_online(id));
    // The server's close frame is waiting to be read.
    socket.close_code().await;
}

#[tokio::test]
async fn a_client_that_keeps_answering_stays_connected() {
    let server = TestServer::start_with(|state| {
        state.keepalive.interval = ms(100);
        state.keepalive.timeout = ms(500);
    })
    .await;
    let (token, id) = server.register("Ayse").await;
    let mut socket = server.ws(&token).await;
    // Reading answers the pings, so the connection outlives several timeouts.
    socket.no_event("nothing", 1500).await;
    assert!(server.state().hub.is_online(id));
}

#[tokio::test]
async fn oversized_frame_closes_the_connection() {
    let server = TestServer::start().await;
    let (token, id) = server.register("Ayse").await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    socket.send_text("x".repeat(300 * 1024)).await;
    socket.close_code().await;
    wait_offline(&server, id).await;
}

#[tokio::test]
async fn unknown_messages_are_ignored() {
    let server = TestServer::start().await;
    let (token, id) = server.register("Ayse").await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    socket
        .send(json!({ "type": "callStart", "convoId": 1 }))
        .await;
    socket.send_text("garbage".into()).await;
    socket.send(json!([1, 2])).await;
    socket
        .send(json!({ "type": "setStatus", "status": "dnd" }))
        .await;
    status_of(&mut socket, id, "dnd").await;
}

#[tokio::test]
async fn the_9th_connection_of_a_user_is_closed_with_1008() {
    let server = TestServer::start().await;
    let (token, id) = server.register("Ayse").await;
    let mut open = Vec::new();
    for _ in 0..8 {
        let mut socket = server.ws(&token).await;
        socket.next_event("init").await;
        open.push(socket);
    }
    let mut ninth = server.ws(&token).await;
    assert_eq!(ninth.close_code().await, Some(1008));
    assert!(server.state().hub.is_online(id));
    // Once one closes, a new one gets in.
    open.pop().unwrap().close().await;
    for _ in 0..250 {
        if server.state().hub.connection_count(id) < 8 {
            break;
        }
        tokio::time::sleep(ms(20)).await;
    }
    assert!(
        server.state().hub.connection_count(id) < 8,
        "the closed connection was still registered after 5 s"
    );
    let mut again = server.ws(&token).await;
    assert_eq!(again.next_event("init").await["me"]["id"], id);
}

async fn set_pref(server: &TestServer, id: i64, status: &str) {
    sqlx::query("UPDATE users SET status_pref = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(&server.state().db)
        .await
        .unwrap();
}

#[tokio::test]
async fn invisible_connect_and_disconnect_reach_only_own_connections() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    set_pref(&server, a, "invisible").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    user_update(&mut socket_b, b, |_| true).await;

    // The first connection hears its own update; the friend hears nothing.
    let mut first = server.ws(&token_a).await;
    first.next_event("init").await;
    status_of(&mut first, a, "invisible").await;
    socket_b.no_event("userUpdated", 400).await;

    // A second connection while the first is idle: the first one sees it.
    first.send(json!({ "type": "idle", "idle": true })).await;
    let mut second = server.ws(&token_a).await;
    second.next_event("init").await;
    status_of(&mut first, a, "invisible").await;
    socket_b.no_event("userUpdated", 400).await;

    // Closing the busy one makes the user idle, closing the last one
    // offline: neither reaches the friend.
    second.close().await;
    status_of(&mut first, a, "invisible").await;
    first.close().await;
    wait_offline(&server, a).await;
    socket_b.no_event("userUpdated", 400).await;
}

#[tokio::test]
async fn a_pending_requester_gets_no_live_status() {
    let server = TestServer::start().await;
    let (token_a, _) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    socket_b
        .send(json!({ "type": "setStatus", "status": "dnd", "customStatus": "Toplantıda" }))
        .await;
    status_of(&mut socket_b, b, "dnd").await;
    let mut socket_a = server.ws(&token_a).await;
    socket_a.next_event("init").await;

    socket_a
        .send(json!({ "type": "friendRequest", "name": "Berk" }))
        .await;
    let out = socket_a.next_event("friendUpdate").await;
    assert_eq!(out["relation"], "outgoing");
    assert_eq!(out["user"]["status"], "offline", "{out}");
    assert_eq!(out["user"]["customStatus"], "", "{out}");
    let incoming = socket_b.next_event("friendUpdate").await;
    assert_eq!(incoming["user"]["status"], "offline", "{incoming}");

    // No presence or profile updates go to the pending side.
    socket_b
        .send(json!({ "type": "setStatus", "status": "online", "customStatus": "x" }))
        .await;
    socket_b
        .send(json!({ "type": "updateProfile", "about": "merhaba" }))
        .await;
    socket_b.close().await;
    wait_offline(&server, b).await;
    socket_a.no_event("userUpdated", 400).await;

    // Nor does a fresh init show the pending user's live status.
    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    let mut again = server.ws(&token_a).await;
    let init = again.next_event("init").await;
    let b_view = init["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["id"] == b)
        .unwrap()
        .clone();
    assert_eq!(b_view["status"], "offline", "{b_view}");
    assert_eq!(b_view["customStatus"], "", "{b_view}");
}

#[tokio::test]
async fn a_dm_partner_who_is_no_longer_a_friend_gets_no_presence() {
    let server = TestServer::start().await;
    let (token_a, a) = server.register("Ayse").await;
    let (token_b, b) = server.register("Berk").await;
    server.insert_friendship(a, b, "accepted").await;
    let mut socket_a = server.ws(&token_a).await;
    socket_a.next_event("init").await;
    socket_a
        .send(json!({ "type": "openDm", "userId": b }))
        .await;
    socket_a.next_event("convoUpdated").await;
    socket_a
        .send(json!({ "type": "friendRemove", "userId": b }))
        .await;
    socket_a.next_event("friendUpdate").await;

    let mut socket_b = server.ws(&token_b).await;
    socket_b.next_event("init").await;
    socket_b
        .send(json!({ "type": "setStatus", "status": "dnd", "customStatus": "x" }))
        .await;
    status_of(&mut socket_b, b, "dnd").await;
    socket_b.close().await;
    wait_offline(&server, b).await;
    socket_a.no_event("userUpdated", 400).await;
}

#[test]
fn mention_rule() {
    use crate::model::mentions;
    let key = name_key("Ayşe");
    assert!(mentions("@Ayşe", &key));
    assert!(mentions("selam @AYŞE, nasılsın", &key));
    assert!(mentions("x\n@ayşe.", &key));
    assert!(!mentions("@ayşe2", &key));
    assert!(!mentions("mail@ayşe.com", &key));
    assert!(!mentions("ayşe", &key));
    assert!(mentions("@irem", &name_key("İrem")));
}
