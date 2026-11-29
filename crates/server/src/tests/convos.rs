//! The conversation messages (docs/PROTOCOL.md `openDm`, `closeConvo`,
//! `createGroup`, `groupAdd`, `groupLeave`, `groupRemove`, `groupEdit`) and
//! posting a message.

use super::*;

/// A signed-in user with a socket that has seen its `init`.
async fn online(server: &TestServer, name: &str) -> (TestSocket, i64) {
    let (token, id) = server.register(name).await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    (socket, id)
}

async fn befriend(server: &TestServer, a: i64, b: i64) {
    server.insert_friendship(a, b, "accepted").await;
}

async fn post(server: &TestServer, convo_id: i64, user_id: i64, text: &str) -> i64 {
    crate::messages::post_message(
        server.state(),
        convo_id,
        user_id,
        "text",
        text,
        &json!([]),
        None,
    )
    .await
}

/// Creates a group of `me` and `ids` (all friends) and returns its Convo.
async fn group(socket: &mut TestSocket, ids: &[i64]) -> Value {
    socket
        .send(json!({ "type": "createGroup", "userIds": ids, "name": "Ekip", "forceGroup": true }))
        .await;
    socket.next_event("convoUpdated").await["convo"].clone()
}

async fn count(server: &TestServer, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&server.state().db)
        .await
        .unwrap()
}

async fn is_hidden(server: &TestServer, convo_id: i64, user_id: i64) -> bool {
    sqlx::query_scalar("SELECT hidden FROM convo_members WHERE convo_id = ? AND user_id = ?")
        .bind(convo_id)
        .bind(user_id)
        .fetch_one(&server.state().db)
        .await
        .unwrap()
}

fn members(convo: &Value) -> Vec<i64> {
    convo["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect()
}

/// Reads `message` events until a system message with `action`; its text.
async fn system_text(socket: &mut TestSocket, action: &str) -> Value {
    loop {
        let event = socket.next_event("message").await;
        let message = &event["message"];
        if message["kind"] == "system" {
            let text: Value = serde_json::from_str(message["text"].as_str().unwrap()).unwrap();
            if text["action"] == action {
                return text;
            }
        }
    }
}

#[tokio::test]
async fn open_dm_is_hidden_for_the_other_until_the_first_message() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (token_b, id_b) = server.register("Berk").await;
    let mut b = server.ws(&token_b).await;
    b.next_event("init").await;
    befriend(&server, id_a, id_b).await;
    a.send(json!({ "type": "openDm", "userId": id_b })).await;
    let opened = a.next_event("convoUpdated").await;
    assert_eq!(opened["open"], true);
    assert_eq!(opened["convo"]["kind"], "dm");
    assert_eq!(opened["convo"]["hidden"], false);
    assert_eq!(members(&opened["convo"]), vec![id_a, id_b]);
    assert_eq!(opened["users"].as_array().unwrap().len(), 2);
    let convo_id = opened["convo"]["id"].as_i64().unwrap();
    b.no_event("convoUpdated", 300).await;

    // B's next init lists it, hidden.
    let mut b2 = server.ws(&token_b).await;
    let init = b2.next_event("init").await;
    let convos = init["convos"].as_array().unwrap();
    assert_eq!(convos.len(), 1);
    assert_eq!(convos[0]["id"], convo_id);
    assert_eq!(convos[0]["hidden"], true);

    post(&server, convo_id, id_a, "selam").await;
    // `convoUpdated` first, then `message`: read in that order.
    let shown = b.next_event("convoUpdated").await;
    assert_eq!(shown["convo"]["hidden"], false);
    assert!(shown.get("open").is_none());
    let message = b.next_event("message").await;
    assert_eq!(message["message"]["text"], "selam");
    assert_eq!(message["message"]["convoId"], convo_id);
    assert!(!is_hidden(&server, convo_id, id_b).await);
}

#[tokio::test]
async fn open_dm_reuses_the_existing_one() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    befriend(&server, id_a, id_b).await;
    a.send(json!({ "type": "openDm", "userId": id_b })).await;
    let first = a.next_event("convoUpdated").await["convo"]["id"].clone();
    a.send(json!({ "type": "closeConvo", "convoId": first }))
        .await;
    assert_eq!(a.next_event("convoUpdated").await["convo"]["hidden"], true);
    a.send(json!({ "type": "openDm", "userId": id_b })).await;
    let again = a.next_event("convoUpdated").await;
    assert_eq!(again["convo"]["id"], first);
    assert_eq!(again["convo"]["hidden"], false);
    b.send(json!({ "type": "openDm", "userId": id_a })).await;
    assert_eq!(b.next_event("convoUpdated").await["convo"]["id"], first);
    assert_eq!(count(&server, "convos").await, 1);
    assert_eq!(count(&server, "convo_members").await, 2);
}

#[tokio::test]
async fn open_dm_only_with_accepted_friends() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (_, stranger) = online(&server, "Cem").await;
    let (_, pending) = online(&server, "Deniz").await;
    let (_, friend) = online(&server, "Ece").await;
    server.insert_friendship(id_a, pending, "pending").await;
    befriend(&server, id_a, friend).await;
    a.send(json!({ "type": "openDm", "userId": stranger }))
        .await;
    a.send(json!({ "type": "openDm", "userId": id_a })).await;
    a.send(json!({ "type": "openDm", "userId": 9999 })).await;
    // A pending request is not enough.
    a.send(json!({ "type": "openDm", "userId": pending })).await;
    a.no_event("convoUpdated", 400).await;
    assert_eq!(count(&server, "convos").await, 0);
    a.send(json!({ "type": "openDm", "userId": friend })).await;
    a.next_event("convoUpdated").await;
    assert_eq!(count(&server, "convos").await, 1);
}

#[tokio::test]
async fn create_group_takes_friends_only_and_at_most_9_others() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (_, stranger) = online(&server, "Yabanci").await;
    let mut friends = Vec::new();
    for n in 0..12 {
        let (_, id) = server.register(&format!("Dost{n}")).await;
        befriend(&server, id_a, id).await;
        friends.push(id);
    }
    let mut ids = vec![stranger, id_a, friends[0]];
    ids.extend(friends.iter().copied());
    a.send(json!({ "type": "createGroup", "userIds": ids, "name": "Büyük", "forceGroup": true }))
        .await;
    let convo = a.next_event("convoUpdated").await;
    assert_eq!(convo["open"], true);
    let list = members(&convo["convo"]);
    assert_eq!(list.len(), 10);
    assert_eq!(list[0], id_a);
    assert!(!list.contains(&stranger));
    assert_eq!(list[1..], friends[..9]);
    assert_eq!(convo["convo"]["kind"], "group");
    assert_eq!(convo["convo"]["ownerId"], id_a);
    assert_eq!(convo["convo"]["name"], "Büyük");

    a.send(json!({ "type": "createGroup", "userIds": [stranger], "name": "x" }))
        .await;
    let error = a.next_event("error").await;
    assert_eq!(error["message"], "Grup için en az bir arkadaş seç.");
}

#[tokio::test]
async fn create_group_with_one_friend_opens_a_dm_unless_forced() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (_, id_b) = online(&server, "Berk").await;
    befriend(&server, id_a, id_b).await;
    a.send(json!({ "type": "createGroup", "userIds": [id_b], "name": "Ekip" }))
        .await;
    let dm = a.next_event("convoUpdated").await;
    assert_eq!(dm["open"], true);
    assert_eq!(dm["convo"]["kind"], "dm");
    a.send(json!({ "type": "createGroup", "userIds": [id_b], "name": "Ekip\u{7} ", "forceGroup": true }))
        .await;
    let forced = a.next_event("convoUpdated").await;
    assert_eq!(forced["convo"]["kind"], "group");
    assert_eq!(forced["convo"]["name"], "Ekip");
    assert_eq!(members(&forced["convo"]), vec![id_a, id_b]);
    a.send(json!({ "type": "createGroup", "userIds": [id_b], "forceGroup": true }))
        .await;
    assert!(a.next_event("convoUpdated").await["convo"]["name"].is_null());
}

#[tokio::test]
async fn group_member_users_include_non_friends() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    let (mut c, id_c) = online(&server, "Cem").await;
    befriend(&server, id_a, id_b).await;
    befriend(&server, id_a, id_c).await;
    let convo = group(&mut a, &[id_b, id_c]).await;
    for socket in [&mut b, &mut c] {
        let update = socket.next_event("convoUpdated").await;
        assert_eq!(update["convo"]["id"], convo["id"]);
        assert!(update.get("open").is_none());
        let users = update["users"].as_array().unwrap();
        let names: Vec<&str> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"Cem") && names.contains(&"Berk") && names.contains(&"Ayse"));
    }
}

#[tokio::test]
async fn group_add_starts_the_read_position_at_the_last_message() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    let (mut c, id_c) = online(&server, "Cem").await;
    let (_, id_d) = online(&server, "Deniz").await;
    befriend(&server, id_a, id_b).await;
    befriend(&server, id_a, id_c).await;
    let convo = group(&mut a, &[id_b]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    b.next_event("convoUpdated").await;
    post(&server, convo_id, id_b, "bir").await;
    post(&server, convo_id, id_b, "iki").await;
    // Deniz is not Ayse's friend: dropped.
    a.send(json!({ "type": "groupAdd", "convoId": convo_id, "userIds": [id_c, id_d] }))
        .await;
    let added = c.next_event("convoUpdated").await;
    assert_eq!(added["convo"]["unread"], 0);
    assert_eq!(added["convo"]["mentions"], 0);
    assert_eq!(
        added["convo"]["lastReadId"],
        added["convo"]["lastMessageId"]
    );
    assert_eq!(members(&added["convo"]), vec![id_a, id_b, id_c]);
    let text = system_text(&mut b, "added").await;
    assert_eq!(text["users"], json!([id_c]));
    let rest = b.next_event("convoUpdated").await;
    assert_eq!(members(&rest["convo"]), vec![id_a, id_b, id_c]);
    a.next_event("convoUpdated").await;
    // Not a friend of the member's: nothing happens.
    c.send(json!({ "type": "groupAdd", "convoId": convo_id, "userIds": [id_d] }))
        .await;
    a.no_event("convoUpdated", 300).await;
    assert_eq!(count(&server, "convo_members").await, 3);
}

#[tokio::test]
async fn group_add_stops_at_10_members() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let mut ids = Vec::new();
    for n in 0..11 {
        let (_, id) = server.register(&format!("Dost{n}")).await;
        befriend(&server, id_a, id).await;
        ids.push(id);
    }
    let convo = group(&mut a, &ids[..8]).await;
    assert_eq!(members(&convo).len(), 9);
    a.send(
        json!({ "type": "groupAdd", "convoId": convo["id"], "userIds": [ids[8], ids[9], ids[10]] }),
    )
    .await;
    let update = a.next_event("convoUpdated").await;
    assert_eq!(members(&update["convo"]).len(), 10);
    assert_eq!(members(&update["convo"])[9], ids[8]);
}

#[tokio::test]
async fn leave_passes_ownership_to_the_earliest_joined() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    let (mut c, id_c) = online(&server, "Cem").await;
    befriend(&server, id_a, id_b).await;
    befriend(&server, id_a, id_c).await;
    let convo = group(&mut a, &[id_b, id_c]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    b.next_event("convoUpdated").await;
    c.next_event("convoUpdated").await;
    // A non-owner leaving keeps the owner.
    c.send(json!({ "type": "groupLeave", "convoId": convo_id }))
        .await;
    assert_eq!(c.next_event("convoRemoved").await["convoId"], convo_id);
    assert_eq!(system_text(&mut b, "left").await["action"], "left");
    let update = b.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["ownerId"], id_a);
    assert_eq!(members(&update["convo"]), vec![id_a, id_b]);
    // The owner leaving passes it on.
    a.send(json!({ "type": "groupLeave", "convoId": convo_id }))
        .await;
    assert_eq!(a.next_event("convoRemoved").await["convoId"], convo_id);
    let update = b.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["ownerId"], id_b);
    assert_eq!(members(&update["convo"]), vec![id_b]);
}

#[tokio::test]
async fn leave_picks_the_earliest_joined_not_the_lowest_id() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    let (_, id_c) = online(&server, "Cem").await;
    befriend(&server, id_a, id_b).await;
    befriend(&server, id_a, id_c).await;
    // Cem joins before Berk although Berk has the smaller id.
    let convo = group(&mut a, &[id_c, id_b]).await;
    b.next_event("convoUpdated").await;
    a.send(json!({ "type": "groupLeave", "convoId": convo["id"] }))
        .await;
    let update = b.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["ownerId"], id_c);
}

#[tokio::test]
async fn last_member_leaving_deletes_the_group() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    befriend(&server, id_a, id_b).await;
    let convo = group(&mut a, &[id_b]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    b.send(json!({ "type": "groupLeave", "convoId": convo_id }))
        .await;
    b.next_event("convoRemoved").await;
    a.next_event("convoUpdated").await;
    assert_eq!(count(&server, "convos").await, 1);
    a.send(json!({ "type": "groupLeave", "convoId": convo_id }))
        .await;
    a.next_event("convoRemoved").await;
    a.no_event("convoUpdated", 200).await;
    assert_eq!(count(&server, "convos").await, 0);
    assert_eq!(count(&server, "convo_members").await, 0);
    assert_eq!(count(&server, "messages").await, 0);
}

#[tokio::test]
async fn remove_is_owner_only() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    let (mut c, id_c) = online(&server, "Cem").await;
    befriend(&server, id_a, id_b).await;
    befriend(&server, id_a, id_c).await;
    let convo = group(&mut a, &[id_b, id_c]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    b.next_event("convoUpdated").await;
    c.next_event("convoUpdated").await;
    b.send(json!({ "type": "groupRemove", "convoId": convo_id, "userId": id_c }))
        .await;
    c.no_event("convoRemoved", 300).await;
    assert_eq!(count(&server, "convo_members").await, 3);
    a.send(json!({ "type": "groupRemove", "convoId": convo_id, "userId": id_a }))
        .await;
    a.no_event("convoRemoved", 200).await;
    assert_eq!(count(&server, "convo_members").await, 3);

    a.send(json!({ "type": "groupRemove", "convoId": convo_id, "userId": id_c }))
        .await;
    assert_eq!(system_text(&mut c, "removed").await["users"], json!([id_c]));
    assert_eq!(c.next_event("convoRemoved").await["convoId"], convo_id);
    let update = b.next_event("convoUpdated").await;
    assert_eq!(members(&update["convo"]), vec![id_a, id_b]);
    assert_eq!(count(&server, "convo_members").await, 2);
}

#[tokio::test]
async fn edit_posts_renamed_and_follows_the_icon_rules() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    befriend(&server, id_a, id_b).await;
    let convo = group(&mut a, &[id_b]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    b.next_event("convoUpdated").await;
    std::fs::create_dir_all(server.attachment_dir()).unwrap();
    let stem = "ab".repeat(16);
    std::fs::write(server.attachment_dir().join(format!("{stem}.png")), b"x").unwrap();
    let icon = format!("/uploads/{stem}.png");

    // Nothing changes: nothing is sent.
    b.send(json!({ "type": "groupEdit", "convoId": convo_id, "name": "Ekip", "icon": 5 }))
        .await;
    a.no_event("convoUpdated", 300).await;

    // A new icon alone: no renamed message.
    b.send(json!({ "type": "groupEdit", "convoId": convo_id, "name": "Ekip", "icon": icon }))
        .await;
    let update = a.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["icon"], icon);
    assert_eq!(update["convo"]["name"], "Ekip");
    assert_eq!(count(&server, "messages").await, 1);
    b.next_event("convoUpdated").await;

    // An unknown file keeps the icon; the name changes.
    let missing = format!("/uploads/{}.png", "cd".repeat(16));
    b.send(
        json!({ "type": "groupEdit", "convoId": convo_id, "name": " Yeni Ad ", "icon": missing }),
    )
    .await;
    assert_eq!(system_text(&mut a, "renamed").await["name"], "Yeni Ad");
    let update = a.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["icon"], icon);
    assert_eq!(update["convo"]["name"], "Yeni Ad");
    b.next_event("convoUpdated").await;

    // null removes the icon; an empty name becomes null.
    a.send(json!({ "type": "groupEdit", "convoId": convo_id, "name": "", "icon": null }))
        .await;
    let update = b.next_event("convoUpdated").await;
    assert!(update["convo"]["icon"].is_null());
    assert!(update["convo"]["name"].is_null());
    assert_eq!(count(&server, "messages").await, 3);
}

#[tokio::test]
async fn close_convo_hides_it_for_the_sender_only() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let (mut b, id_b) = online(&server, "Berk").await;
    befriend(&server, id_a, id_b).await;
    a.send(json!({ "type": "openDm", "userId": id_b })).await;
    let convo_id = a.next_event("convoUpdated").await["convo"]["id"]
        .as_i64()
        .unwrap();
    post(&server, convo_id, id_a, "selam").await;
    b.next_event("message").await;
    a.send(json!({ "type": "closeConvo", "convoId": convo_id }))
        .await;
    let update = a.next_event("convoUpdated").await;
    assert_eq!(update["convo"]["hidden"], true);
    assert!(update.get("open").is_none());
    b.no_event("convoUpdated", 300).await;
    assert!(is_hidden(&server, convo_id, id_a).await);
    assert!(!is_hidden(&server, convo_id, id_b).await);
    // Not a member: ignored.
    let (mut c, _) = online(&server, "Cem").await;
    c.send(json!({ "type": "closeConvo", "convoId": convo_id }))
        .await;
    c.no_event("convoUpdated", 200).await;
}

#[tokio::test]
async fn unread_and_mentions_counts() {
    let server = TestServer::start().await;
    let (token_can, id_can) = server.register("Can").await;
    let mut can = server.ws(&token_can).await;
    can.next_event("init").await;
    let (token_ayse, id_ayse) = server.register("Ayşe").await;
    let (token_irem, id_irem) = server.register("İrem").await;
    befriend(&server, id_can, id_ayse).await;
    befriend(&server, id_can, id_irem).await;
    let convo = group(&mut can, &[id_ayse, id_irem]).await;
    let convo_id = convo["id"].as_i64().unwrap();
    // Her own message never counts, even when it mentions her.
    post(&server, convo_id, id_ayse, "@ayşe kendime not").await;
    for text in [
        "@ayşe selam",
        "@irem selam",
        "@Ayşe, bak",
        "@ayşe2 değil",
        "mail@ayşe.com değil",
        "merhaba",
    ] {
        post(&server, convo_id, id_can, text).await;
    }
    // Ayşe's own message moved her position past `created`: six unread.
    let mut ayse = server.ws(&token_ayse).await;
    let init = ayse.next_event("init").await;
    assert_eq!(init["convos"][0]["unread"], 6);
    assert_eq!(init["convos"][0]["mentions"], 2);
    // İrem read nothing: `created`, Ayşe's note and the six.
    let mut irem = server.ws(&token_irem).await;
    let init = irem.next_event("init").await;
    assert_eq!(init["convos"][0]["unread"], 8);
    assert_eq!(init["convos"][0]["mentions"], 1);
    assert_eq!(init["convos"][0]["lastReadId"], 0);
    // Can's own messages never count for Can.
    let mut again = server.ws(&token_can).await;
    let init = again.next_event("init").await;
    assert_eq!(init["convos"][0]["unread"], 0);
    assert_eq!(init["convos"][0]["mentions"], 0);
}

#[tokio::test]
async fn a_huge_user_list_is_capped() {
    let server = TestServer::start().await;
    let (mut a, id_a) = online(&server, "Ayse").await;
    let mut friends = Vec::new();
    for n in 0..12 {
        let (_, id) = server.register(&format!("Dost{n}")).await;
        befriend(&server, id_a, id).await;
        friends.push(id);
    }
    // 12 friends, then thousands of unknown ids and repeats.
    let mut ids: Vec<i64> = friends.clone();
    ids.extend((0..5000).map(|n| 100_000 + n % 7));
    let started = std::time::Instant::now();
    a.send(json!({ "type": "createGroup", "userIds": ids, "forceGroup": true }))
        .await;
    let convo = a.next_event("convoUpdated").await;
    assert_eq!(members(&convo["convo"]).len(), 10);
    // Only the first entries are looked at: friends past them are dropped.
    let mut late: Vec<i64> = vec![100_000; 4000];
    late.push(friends[0]);
    let convo_id = convo["convo"]["id"].as_i64().unwrap();
    a.send(json!({ "type": "groupAdd", "convoId": convo_id, "userIds": late }))
        .await;
    a.no_event("convoUpdated", 200).await;
    assert_eq!(count(&server, "convo_members").await, 10);
    // Repeats of one friend add that friend once.
    let (_, extra) = online(&server, "Ekstra").await;
    befriend(&server, id_a, extra).await;
    let small = group(&mut a, &[friends[0]]).await;
    a.send(json!({ "type": "groupAdd", "convoId": small["id"], "userIds": vec![extra; 5000] }))
        .await;
    let update = a.next_event("convoUpdated").await;
    assert_eq!(members(&update["convo"]).len(), 3);
    assert!(started.elapsed() < Duration::from_secs(2));
}
