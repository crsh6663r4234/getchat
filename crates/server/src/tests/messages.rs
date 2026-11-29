//! The message handlers (docs/PROTOCOL.md `history`, `send`, `edit`,
//! `delete`, `react`, `pin`, `pins`, `typing`, `read`) over real sockets.

use super::*;

/// A signed-in user with a socket that has seen its `init`.
async fn online(server: &TestServer, name: &str) -> (TestSocket, i64) {
    let (token, id) = server.register(name).await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    (socket, id)
}

/// Two friends and their DM: both sockets, both ids and the convo id.
async fn dm(server: &TestServer) -> (TestSocket, i64, TestSocket, i64, i64) {
    let (token, a, id_a, b, id_b, convo) = dm_with_token(server).await;
    let _ = token;
    (a, id_a, b, id_b, convo)
}

/// Like `dm`, with the first user's token first.
async fn dm_with_token(server: &TestServer) -> (String, TestSocket, i64, TestSocket, i64, i64) {
    let (token, id_a) = server.register("Ayse").await;
    let mut a = server.ws(&token).await;
    a.next_event("init").await;
    let (b, id_b) = online(server, "Berk").await;
    server.insert_friendship(id_a, id_b, "accepted").await;
    a.send(json!({ "type": "openDm", "userId": id_b })).await;
    let convo = a.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap();
    (token, a, id_a, b, id_b, convo)
}

async fn post_kind(
    server: &TestServer,
    convo_id: i64,
    user_id: i64,
    kind: &str,
    text: &str,
) -> i64 {
    crate::messages::post_message(
        server.state(),
        convo_id,
        user_id,
        kind,
        text,
        &json!([]),
        None,
    )
    .await
}

async fn post(server: &TestServer, convo_id: i64, user_id: i64, text: &str) -> i64 {
    post_kind(server, convo_id, user_id, "text", text).await
}

fn ids(event: &Value) -> Vec<i64> {
    event["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["id"].as_i64().unwrap())
        .collect()
}

async fn count(server: &TestServer, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&server.state().db)
        .await
        .unwrap()
}

/// Sends a text and returns the `message` event that follows.
async fn say(socket: &mut TestSocket, convo_id: i64, text: &str) -> Value {
    socket
        .send(json!({ "type": "send", "convoId": convo_id, "text": text }))
        .await;
    socket.next_event("message").await["message"].clone()
}

/// A file in the upload folder; its url.
fn upload(server: &TestServer, fill: &str) -> String {
    let dir = server.attachment_dir();
    std::fs::create_dir_all(dir).unwrap();
    let name = format!("{}.png", fill.repeat(32));
    std::fs::write(dir.join(&name), b"x").unwrap();
    format!("/uploads/{name}")
}

#[tokio::test]
async fn history_pages_of_50_and_around() {
    let server = TestServer::start().await;
    let (mut a, id_a, _b, _id_b, convo) = dm(&server).await;
    for n in 1..=120 {
        post(&server, convo, id_a, &format!("m{n}")).await;
    }
    a.send(json!({ "type": "history", "convoId": convo })).await;
    let newest = a.next_event("history").await;
    assert_eq!(newest["convoId"], convo);
    assert_eq!(ids(&newest), (71..=120).collect::<Vec<_>>());
    assert_eq!(newest["hasMore"], true);
    assert!(newest["before"].is_null() && newest["around"].is_null());

    a.send(json!({ "type": "history", "convoId": convo, "before": 71 }))
        .await;
    let older = a.next_event("history").await;
    assert_eq!(ids(&older), (21..=70).collect::<Vec<_>>());
    assert_eq!(older["hasMore"], true);
    assert_eq!(older["before"], 71);

    a.send(json!({ "type": "history", "convoId": convo, "before": 21 }))
        .await;
    let oldest = a.next_event("history").await;
    assert_eq!(ids(&oldest), (1..=20).collect::<Vec<_>>());
    assert_eq!(oldest["hasMore"], false);

    a.send(json!({ "type": "history", "convoId": convo, "around": 60 }))
        .await;
    let around = a.next_event("history").await;
    assert_eq!(ids(&around), (31..=80).collect::<Vec<_>>());
    assert_eq!(around["hasMore"], false);
    assert_eq!(around["around"], 60);
}

#[tokio::test]
async fn history_and_pins_are_for_members_only() {
    let server = TestServer::start().await;
    let (_a, id_a, _b, _id_b, convo) = dm(&server).await;
    post(&server, convo, id_a, "gizli").await;
    let (mut c, _) = online(&server, "Can").await;
    c.send(json!({ "type": "history", "convoId": convo })).await;
    c.send(json!({ "type": "pins", "convoId": convo })).await;
    c.no_event("history", 300).await;
    c.no_event("pins", 100).await;
}

#[tokio::test]
async fn send_needs_friendship_in_a_dm() {
    let server = TestServer::start().await;
    let (mut a, _id_a, _b, _id_b, convo) = dm(&server).await;
    sqlx::query("DELETE FROM friendships")
        .execute(&server.state().db)
        .await
        .unwrap();
    a.send(json!({ "type": "send", "convoId": convo, "text": "selam" }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(
        error["message"],
        "Mesaj göndermek için arkadaş olmanız gerekiyor."
    );
    assert_eq!(count(&server, "messages").await, 0);
}

#[tokio::test]
async fn send_works_between_friends_and_reaches_both() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let message = say(&mut a, convo, "  selam  ").await;
    assert_eq!(message["text"], "selam");
    assert_eq!(message["userId"], id_a);
    assert_eq!(message["kind"], "text");
    assert_eq!(
        b.next_event("message").await["message"]["id"],
        message["id"]
    );
}

/// The default count (12) with a window no slow machine outlasts, so the
/// tests do not depend on how fast they run; the default itself is checked by
/// a unit test in `app_state`.
fn long_window(state: &mut AppState) {
    state.send_limit = crate::app_state::SendLimit {
        window: Duration::from_secs(60),
        ..Default::default()
    };
}

#[tokio::test]
async fn send_limit_12_per_5_seconds() {
    let server = TestServer::start_with(long_window).await;
    let (token, mut a, _id_a, _b, _id_b, convo) = dm_with_token(&server).await;
    for n in 0..12 {
        a.send(json!({ "type": "send", "convoId": convo, "text": format!("m{n}") }))
            .await;
    }
    a.send(json!({ "type": "send", "convoId": convo, "text": "fazla" }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(error["message"], "Çok hızlı yazıyorsun, biraz bekle.");
    // The twelve were stored, the thirteenth was not.
    let stored: Vec<String> = sqlx::query_scalar("SELECT text FROM messages ORDER BY id")
        .fetch_all(&server.state().db)
        .await
        .unwrap();
    assert_eq!(stored.len(), 12);
    assert!(!stored.contains(&"fazla".to_owned()));
    // Another connection of the same user has its own allowance.
    let mut other = server.ws(&token).await;
    other.next_event("init").await;
    other
        .send(json!({ "type": "send", "convoId": convo, "text": "x" }))
        .await;
    other.no_event("error", 200).await;
}

#[tokio::test]
async fn send_trims_cuts_and_checks_attachments() {
    let server = TestServer::start().await;
    let (mut a, _id_a, _b, _id_b, convo) = dm(&server).await;
    // 4001 two-byte characters: cut by characters, not bytes.
    let message = say(&mut a, convo, &"ş".repeat(4001)).await;
    assert_eq!(message["text"].as_str().unwrap().chars().count(), 4000);

    let real = upload(&server, "a");
    let missing = format!("/uploads/{}.png", "b".repeat(32));
    a.send(json!({
        "type": "send", "convoId": convo, "text": "",
        "attachments": [
            { "url": real, "name": "r.png", "size": 1, "type": "image/png", "spoiler": true },
            { "url": missing, "name": "m.png", "size": 1, "type": "image/png" },
            { "url": "https://evil.example/x.png", "name": "e.png", "size": 1, "type": "image/png" },
            { "url": "/uploads/../../etc/passwd", "name": "p", "size": 1, "type": "x" }
        ]
    }))
    .await;
    let message = a.next_event("message").await["message"].clone();
    let attachments = message["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["url"], real);
    assert_eq!(attachments[0]["spoiler"], true);
    assert_eq!(attachments[0]["name"], "r.png");

    let before = count(&server, "messages").await;
    a.send(
        json!({ "type": "send", "convoId": convo, "text": "   ", "attachments": [
        { "url": missing, "name": "m.png", "size": 1, "type": "image/png" }
    ] }),
    )
    .await;
    a.send(json!({ "type": "send", "convoId": convo })).await;
    a.no_event("message", 300).await;
    assert_eq!(count(&server, "messages").await, before);
}

#[tokio::test]
async fn reply_only_within_the_same_convo() {
    let server = TestServer::start().await;
    let (mut a, id_a, _b, _id_b, convo) = dm(&server).await;
    let (_c, id_c) = online(&server, "Can").await;
    server.insert_friendship(id_a, id_c, "accepted").await;
    a.send(json!({ "type": "openDm", "userId": id_c })).await;
    let other = a.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap();
    let first = post(&server, convo, id_a, "ilk").await;
    let elsewhere = post(&server, other, id_a, "baska").await;
    a.next_event("message").await;
    a.next_event("message").await;

    a.send(json!({ "type": "send", "convoId": convo, "text": "a", "replyTo": first }))
        .await;
    let ok = a.next_event("message").await["message"].clone();
    assert_eq!(ok["reply"]["id"], first);
    assert_eq!(ok["reply"]["text"], "ilk");
    assert_eq!(ok["reply"]["hasAttachments"], false);

    a.send(json!({ "type": "send", "convoId": convo, "text": "b", "replyTo": elsewhere }))
        .await;
    assert!(a.next_event("message").await["message"]["reply"].is_null());
    a.send(json!({ "type": "send", "convoId": convo, "text": "c", "replyTo": 99999 }))
        .await;
    assert!(a.next_event("message").await["message"]["reply"].is_null());
}

#[tokio::test]
async fn edit_rules() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let id = say(&mut a, convo, "ilk").await["id"].as_i64().unwrap();
    b.next_event("message").await;

    a.send(json!({ "type": "edit", "id": id, "text": " ikinci " }))
        .await;
    let updated = b.next_event("messageUpdated").await["message"].clone();
    assert_eq!(updated["text"], "ikinci");
    assert!(updated["editedAt"].as_i64().unwrap() > 0);
    a.next_event("messageUpdated").await;

    // Unchanged text and an empty text (no attachments) do nothing, and
    // only the author edits.
    a.send(json!({ "type": "edit", "id": id, "text": "ikinci" }))
        .await;
    a.send(json!({ "type": "edit", "id": id, "text": "   " }))
        .await;
    b.send(json!({ "type": "edit", "id": id, "text": "hack" }))
        .await;
    a.no_event("messageUpdated", 300).await;
    let text: String = sqlx::query_scalar("SELECT text FROM messages WHERE id = ?")
        .bind(id)
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(text, "ikinci");

    // A message with attachments may become empty.
    let file = upload(&server, "c");
    a.send(
        json!({ "type": "send", "convoId": convo, "text": "resim", "attachments": [
        { "url": file, "name": "r.png", "size": 1, "type": "image/png" }
    ] }),
    )
    .await;
    let with = a.next_event("message").await["message"]["id"]
        .as_i64()
        .unwrap();
    a.send(json!({ "type": "edit", "id": with, "text": "" }))
        .await;
    assert_eq!(a.next_event("messageUpdated").await["message"]["text"], "");

    // Only `text` messages are editable.
    let system = post_kind(&server, convo, id_a, "system", "{}").await;
    a.send(json!({ "type": "edit", "id": system, "text": "x" }))
        .await;
    a.no_event("messageUpdated", 300).await;
}

#[tokio::test]
async fn delete_own_or_as_group_owner() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let mine = say(&mut a, convo, "benim").await["id"].as_i64().unwrap();
    b.next_event("message").await;
    let theirs = say(&mut b, convo, "senin").await["id"].as_i64().unwrap();
    // In a DM nobody deletes the other's message.
    a.send(json!({ "type": "delete", "id": theirs })).await;
    b.send(json!({ "type": "delete", "id": mine })).await;
    a.no_event("messageDeleted", 300).await;
    assert_eq!(count(&server, "messages").await, 2);
    a.send(json!({ "type": "delete", "id": mine })).await;
    let event = b.next_event("messageDeleted").await;
    assert_eq!(event["id"], mine);
    assert_eq!(event["convoId"], convo);
    assert_eq!(count(&server, "messages").await, 1);

    // In a group the owner deletes anyone's message, a member only theirs.
    let (_c, id_c) = online(&server, "Can").await;
    server.insert_friendship(id_a, id_c, "accepted").await;
    let id_b: i64 = sqlx::query_scalar("SELECT id FROM users WHERE name = 'Berk'")
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    a.send(json!({ "type": "createGroup", "userIds": [id_b, id_c], "name": "Ekip", "forceGroup": true }))
        .await;
    let group = a.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap();
    let by_b = post(&server, group, id_b, "b yazdi").await;
    let by_a = post(&server, group, id_a, "a yazdi").await;
    b.send(json!({ "type": "delete", "id": by_a })).await;
    a.send(json!({ "type": "delete", "id": by_b })).await;
    let event = a.next_event("messageDeleted").await;
    assert_eq!(event["id"], by_b, "only the owner's delete may succeed");
    b.next_event("messageDeleted").await;
    b.no_event("messageDeleted", 300).await;
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE id = ?")
        .bind(by_a)
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}

#[tokio::test]
async fn react_toggles_keeps_order_and_limits() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, id_b, convo) = dm(&server).await;
    let id = say(&mut a, convo, "tepki").await["id"].as_i64().unwrap();
    b.next_event("message").await;
    let (grin, party) = ("😀", "🎉");
    for (from_b, emoji) in [(false, grin), (true, party), (false, party), (true, grin)] {
        let socket = if from_b { &mut b } else { &mut a };
        socket
            .send(json!({ "type": "react", "id": id, "emoji": emoji }))
            .await;
        a.next_event("messageUpdated").await;
    }
    // Emoji in order of first use, users in reaction order.
    a.send(json!({ "type": "history", "convoId": convo })).await;
    let history = a.next_event("history").await;
    let reactions = &history["messages"][0]["reactions"];
    assert_eq!(reactions[0]["emoji"], grin);
    assert_eq!(reactions[0]["users"], json!([id_a, id_b]));
    assert_eq!(reactions[1]["emoji"], party);
    assert_eq!(reactions[1]["users"], json!([id_b, id_a]));

    // Toggling again removes the sender's reaction.
    a.send(json!({ "type": "react", "id": id, "emoji": grin }))
        .await;
    let updated = a.next_event("messageUpdated").await["message"].clone();
    let party_row = updated["reactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["emoji"] == party)
        .unwrap();
    assert_eq!(party_row["users"], json!([id_b, id_a]));
    assert_eq!(
        updated["reactions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["emoji"] == grin)
            .unwrap()["users"],
        json!([id_b])
    );

    // Invalid emoji are ignored.
    for bad in ["a", "", "x😀", "😀 😀", "1"] {
        a.send(json!({ "type": "react", "id": id, "emoji": bad }))
            .await;
    }
    a.no_event("messageUpdated", 300).await;

    // Two distinct so far (grin by b, party by both); 18 more make 20, the
    // 21st is refused with the text.
    let symbol = |n: u32| char::from_u32(0x2600 + n).unwrap().to_string();
    for n in 0..18 {
        a.send(json!({ "type": "react", "id": id, "emoji": symbol(n) }))
            .await;
        a.next_event("messageUpdated").await;
    }
    a.send(json!({ "type": "react", "id": id, "emoji": "🚀" }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(
        error["message"],
        "Bu mesaja daha fazla farklı tepki eklenemez."
    );
    // An emoji already on the message still goes through for another user.
    b.send(json!({ "type": "react", "id": id, "emoji": symbol(0) }))
        .await;
    let again = a.next_event("messageUpdated").await["message"].clone();
    assert_eq!(again["reactions"].as_array().unwrap().len(), 20);
    // And removing one frees a place.
    a.send(json!({ "type": "react", "id": id, "emoji": symbol(1) }))
        .await;
    a.next_event("messageUpdated").await;
    a.send(json!({ "type": "react", "id": id, "emoji": "🚀" }))
        .await;
    assert_eq!(
        a.next_event("messageUpdated").await["message"]["reactions"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
}

#[tokio::test]
async fn message_actions_are_for_members_only() {
    let server = TestServer::start().await;
    let (mut a, _id_a, _b, _id_b, convo) = dm(&server).await;
    let id = say(&mut a, convo, "x").await["id"].as_i64().unwrap();
    let (mut c, _) = online(&server, "Can").await;
    c.send(json!({ "type": "react", "id": id, "emoji": "😀" }))
        .await;
    c.send(json!({ "type": "pin", "id": id, "pinned": true }))
        .await;
    c.send(json!({ "type": "delete", "id": id })).await;
    c.send(json!({ "type": "typing", "convoId": convo })).await;
    c.send(json!({ "type": "send", "convoId": convo, "text": "iceri" }))
        .await;
    c.send(json!({ "type": "read", "convoId": convo, "messageId": id }))
        .await;
    a.no_event("messageUpdated", 300).await;
    a.no_event("typing", 50).await;
    assert_eq!(count(&server, "reactions").await, 0);
    assert_eq!(count(&server, "messages").await, 1);
}

#[tokio::test]
async fn pin_posts_a_pin_message_and_pins_lists_newest_first() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let first = say(&mut a, convo, "bir").await["id"].as_i64().unwrap();
    let second = say(&mut a, convo, "iki").await["id"].as_i64().unwrap();
    b.next_event("message").await;
    b.next_event("message").await;

    a.send(json!({ "type": "pin", "id": first, "pinned": true }))
        .await;
    let updated = b.next_event("messageUpdated").await["message"].clone();
    assert_eq!(updated["pinned"], true);
    let pin = b.next_event("message").await["message"].clone();
    assert_eq!(pin["kind"], "pin");
    assert_eq!(pin["userId"], id_a);
    let text: Value = serde_json::from_str(pin["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["messageId"], first);

    a.send(json!({ "type": "pin", "id": second, "pinned": true }))
        .await;
    b.next_event("message").await;
    b.send(json!({ "type": "pins", "convoId": convo })).await;
    let pins = b.next_event("pins").await;
    assert_eq!(pins["convoId"], convo);
    assert_eq!(ids(&pins), vec![second, first]);

    a.next_event("messageUpdated").await;
    a.next_event("messageUpdated").await;
    // Pinning again posts nothing more; a pin message cannot be pinned.
    let before = count(&server, "messages").await;
    a.send(json!({ "type": "pin", "id": first, "pinned": true }))
        .await;
    a.send(json!({ "type": "pin", "id": pin["id"], "pinned": true }))
        .await;
    a.no_event("messageUpdated", 300).await;
    assert_eq!(count(&server, "messages").await, before);

    // Unpinning posts no pin message.
    a.send(json!({ "type": "pin", "id": first, "pinned": false }))
        .await;
    let unpinned = a.next_event("messageUpdated").await["message"].clone();
    assert_eq!(unpinned["pinned"], false);
    assert_eq!(count(&server, "messages").await, before);
    a.send(json!({ "type": "pins", "convoId": convo })).await;
    assert_eq!(ids(&a.next_event("pins").await), vec![second]);
}

#[tokio::test]
async fn typing_skips_the_sending_connection() {
    let server = TestServer::start().await;
    let (token_a, id_a) = server.register("Ayse").await;
    let mut a1 = server.ws(&token_a).await;
    a1.next_event("init").await;
    let mut a2 = server.ws(&token_a).await;
    a2.next_event("init").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    server.insert_friendship(id_a, id_b, "accepted").await;
    a1.send(json!({ "type": "openDm", "userId": id_b })).await;
    let convo = a1.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap();
    a1.send(json!({ "type": "typing", "convoId": convo })).await;
    let seen = b.next_event("typing").await;
    assert_eq!(seen["convoId"], convo);
    assert_eq!(seen["userId"], id_a);
    // The user's other connection hears it, the sending one does not.
    assert_eq!(a2.next_event("typing").await["userId"], id_a);
    a1.no_event("typing", 300).await;
}

#[tokio::test]
async fn read_never_moves_backwards() {
    let server = TestServer::start().await;
    let (_a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let mut last = 0;
    for n in 0..5 {
        last = post(&server, convo, id_a, &format!("m{n}")).await;
    }
    b.next_event("convoUpdated").await;
    let third = last - 2;
    b.send(json!({ "type": "read", "convoId": convo, "messageId": third }))
        .await;
    let first = b.next_event("convoUpdated").await;
    assert_eq!(first["convo"]["lastReadId"], third);
    assert_eq!(first["convo"]["unread"], 2);
    b.send(json!({ "type": "read", "convoId": convo, "messageId": 1 }))
        .await;
    assert_eq!(
        b.next_event("convoUpdated").await["convo"]["lastReadId"],
        third
    );
    // Beyond the newest message is cut to it, so later messages stay unread.
    b.send(json!({ "type": "read", "convoId": convo, "messageId": last + 1000 }))
        .await;
    assert_eq!(
        b.next_event("convoUpdated").await["convo"]["lastReadId"],
        last
    );
    post(&server, convo, id_a, "yeni").await;
    b.send(json!({ "type": "read", "convoId": convo, "messageId": 1 }))
        .await;
    assert_eq!(b.next_event("convoUpdated").await["convo"]["unread"], 1);
}

#[tokio::test]
async fn deleted_reply_target_shows_deleted() {
    let server = TestServer::start().await;
    let (mut a, _id_a, mut b, _id_b, convo) = dm(&server).await;
    let target = say(&mut a, convo, "silinecek gizli").await["id"]
        .as_i64()
        .unwrap();
    a.send(json!({ "type": "send", "convoId": convo, "text": "cevap", "replyTo": target }))
        .await;
    let reply = a.next_event("message").await["message"]["id"]
        .as_i64()
        .unwrap();
    a.send(json!({ "type": "delete", "id": target })).await;
    a.next_event("messageDeleted").await;
    b.send(json!({ "type": "history", "convoId": convo })).await;
    let history = b.next_event("history").await;
    assert_eq!(ids(&history), vec![reply]);
    assert_eq!(
        history["messages"][0]["reply"],
        json!({ "id": target, "deleted": true })
    );
    assert!(!history.to_string().contains("silinecek gizli"));
}

#[tokio::test]
async fn message_ids_are_never_reused() {
    let server = TestServer::start().await;
    let (mut a, _id_a, _b, _id_b, convo) = dm(&server).await;
    let newest = say(&mut a, convo, "son").await["id"].as_i64().unwrap();
    a.send(json!({ "type": "delete", "id": newest })).await;
    a.next_event("messageDeleted").await;
    let next = say(&mut a, convo, "yeni").await["id"].as_i64().unwrap();
    assert!(next > newest);
}

#[tokio::test]
async fn deleting_a_message_removes_its_reactions() {
    let server = TestServer::start().await;
    let (mut a, _id_a, _b, _id_b, convo) = dm(&server).await;
    let id = say(&mut a, convo, "x").await["id"].as_i64().unwrap();
    a.send(json!({ "type": "react", "id": id, "emoji": "😀" }))
        .await;
    a.next_event("messageUpdated").await;
    assert_eq!(count(&server, "reactions").await, 1);
    a.send(json!({ "type": "delete", "id": id })).await;
    a.next_event("messageDeleted").await;
    assert_eq!(count(&server, "reactions").await, 0);
}

/// A group of `a` with `b`; the group convo id.
async fn group_of(a: &mut TestSocket, id_b: i64) -> i64 {
    a.send(json!({ "type": "createGroup", "userIds": [id_b], "name": "Ekip", "forceGroup": true }))
        .await;
    a.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn pin_counts_toward_the_send_limit() {
    let server = TestServer::start_with(long_window).await;
    let (mut a, id_a, _b, id_b, _convo) = dm(&server).await;
    let group = group_of(&mut a, id_b).await;
    let mut targets = Vec::new();
    for n in 0..13 {
        targets.push(post(&server, group, id_a, &format!("m{n}")).await);
    }
    // Twelve pins pass; the 13th pin is refused with the send-limit text.
    for id in &targets[..12] {
        a.send(json!({ "type": "pin", "id": id, "pinned": true }))
            .await;
    }
    a.send(json!({ "type": "pin", "id": targets[12], "pinned": true }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(error["message"], "Çok hızlı yazıyorsun, biraz bekle.");
    let pinned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE pinned = 1")
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(pinned, 12);
    let pin_messages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE kind = 'pin'")
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(pin_messages, 12);
    // Unpinning is not sending, and re-pinning a pinned message is a no-op.
    a.send(json!({ "type": "pin", "id": targets[0], "pinned": false }))
        .await;
    a.send(json!({ "type": "pin", "id": targets[1], "pinned": true }))
        .await;
    a.no_event("error", 300).await;
}

#[tokio::test]
async fn pin_in_a_dm_needs_friendship() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    let id = post(&server, convo, id_a, "x").await;
    b.next_event("message").await;
    sqlx::query("DELETE FROM friendships")
        .execute(&server.state().db)
        .await
        .unwrap();
    sqlx::query("UPDATE convo_members SET hidden = 1 WHERE user_id != ?")
        .bind(id_a)
        .execute(&server.state().db)
        .await
        .unwrap();
    a.send(json!({ "type": "pin", "id": id, "pinned": true }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(
        error["message"],
        "Mesaj göndermek için arkadaş olmanız gerekiyor."
    );
    b.no_event("convoUpdated", 300).await;
    assert_eq!(count(&server, "messages").await, 1);
    let pinned: i64 = sqlx::query_scalar("SELECT pinned FROM messages WHERE id = ?")
        .bind(id)
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(pinned, 0);
    let hidden: i64 = sqlx::query_scalar("SELECT hidden FROM convo_members WHERE user_id != ?")
        .bind(id_a)
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(hidden, 1);
}

#[tokio::test]
async fn pins_returns_at_most_the_50_newest() {
    let server = TestServer::start().await;
    let (mut a, id_a, _b, _id_b, convo) = dm(&server).await;
    let mut all = Vec::new();
    for n in 0..60 {
        all.push(post(&server, convo, id_a, &format!("m{n}")).await);
    }
    sqlx::query("UPDATE messages SET pinned = 1")
        .execute(&server.state().db)
        .await
        .unwrap();
    a.send(json!({ "type": "pins", "convoId": convo })).await;
    let pins = a.next_event("pins").await;
    let expected: Vec<i64> = all.iter().rev().take(50).copied().collect();
    assert_eq!(ids(&pins), expected);
}

#[tokio::test]
async fn the_31st_action_in_a_minute_is_refused_across_connections() {
    let server = TestServer::start().await;
    let (token, mut a, _id_a, _b, _id_b, convo) = dm_with_token(&server).await;
    let id = say(&mut a, convo, "x").await["id"].as_i64().unwrap();
    for _ in 0..30 {
        a.send(json!({ "type": "react", "id": id, "emoji": "😀" }))
            .await;
        a.next_event("messageUpdated").await;
    }
    // 30 toggles of one emoji: it is off again.
    assert_eq!(count(&server, "reactions").await, 0);
    a.send(json!({ "type": "react", "id": id, "emoji": "😀" }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(error["message"], "Çok hızlı yazıyorsun, biraz bekle.");
    assert_eq!(count(&server, "reactions").await, 0, "nothing was written");
    // Another connection of the same user shares the allowance.
    let mut other = server.ws(&token).await;
    other.next_event("init").await;
    other
        .send(json!({ "type": "edit", "id": id, "text": "y" }))
        .await;
    assert_eq!(
        other.next_event("error").await["message"],
        "Çok hızlı yazıyorsun, biraz bekle."
    );
    // The friend actions share it too, with their own text.
    other
        .send(json!({ "type": "friendRequest", "name": "Kimse" }))
        .await;
    let answer = other.next_event("friendResult").await;
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["message"], "Çok hızlı yapıyorsun, biraz bekle.");
    other
        .send(json!({ "type": "friendRemove", "userId": 9999 }))
        .await;
    assert_eq!(
        other.next_event("error").await["message"],
        "Çok hızlı yapıyorsun, biraz bekle."
    );
    let text: String = sqlx::query_scalar("SELECT text FROM messages WHERE id = ?")
        .bind(id)
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(text, "x");
}

#[tokio::test]
async fn typing_is_forwarded_at_most_once_per_3_seconds() {
    let server = TestServer::start().await;
    let (mut a, id_a, mut b, _id_b, convo) = dm(&server).await;
    a.send(json!({ "type": "typing", "convoId": convo })).await;
    a.send(json!({ "type": "typing", "convoId": convo })).await;
    assert_eq!(b.next_event("typing").await["userId"], id_a);
    b.no_event("typing", 400).await;
}
