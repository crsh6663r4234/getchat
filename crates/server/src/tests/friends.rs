//! The friend messages (docs/PROTOCOL.md `friendRequest`, `friendRespond`,
//! `friendRemove`).

use super::*;

/// Two signed-in users with sockets that have seen their `init`.
async fn pair(server: &TestServer, a: &str, b: &str) -> ((TestSocket, i64), (TestSocket, i64)) {
    let (token_a, id_a) = server.register(a).await;
    let (token_b, id_b) = server.register(b).await;
    let mut socket_a = server.ws(&token_a).await;
    let mut socket_b = server.ws(&token_b).await;
    socket_a.next_event("init").await;
    socket_b.next_event("init").await;
    ((socket_a, id_a), (socket_b, id_b))
}

async fn request(socket: &mut TestSocket, name: &str) -> Value {
    socket
        .send(json!({ "type": "friendRequest", "name": name }))
        .await;
    socket.next_event("friendResult").await
}

fn result(ok: bool, message: &str) -> Value {
    json!({ "type": "friendResult", "ok": ok, "message": message })
}

async fn relation(server: &TestServer, me: i64, other: i64) -> Option<&'static str> {
    crate::friends::relation(&server.state().db, me, other).await
}

/// Reads `friendUpdate`s until one has relation null.
async fn gone_update(socket: &mut TestSocket) -> Value {
    loop {
        let event = socket.next_event("friendUpdate").await;
        if event["relation"].is_null() {
            return event;
        }
    }
}

#[tokio::test]
async fn request_accept_flow() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, id_b)) = pair(&server, "Ayse", "Berk").await;
    assert_eq!(
        request(&mut a, "Berk").await,
        result(true, "Berk kullanıcısına arkadaşlık isteği gönderildi.")
    );
    let out = a.next_event("friendUpdate").await;
    assert_eq!(out["userId"], id_b);
    assert_eq!(out["relation"], "outgoing");
    assert_eq!(out["user"]["name"], "Berk");
    assert!(out.get("from").is_none());
    let incoming = b.next_event("friendUpdate").await;
    assert_eq!(incoming["userId"], id_a);
    assert_eq!(incoming["relation"], "incoming");
    assert_eq!(incoming["from"], "Ayse");
    assert_eq!(incoming["user"]["name"], "Ayse");

    b.send(json!({ "type": "friendRespond", "userId": id_a, "accept": true }))
        .await;
    let mine = b.next_event("friendUpdate").await;
    assert_eq!(mine["relation"], "friend");
    assert_eq!(mine["userId"], id_a);
    assert!(mine.get("accepted").is_none());
    let theirs = a.next_event("friendUpdate").await;
    assert_eq!(theirs["relation"], "friend");
    assert_eq!(theirs["accepted"], "Berk");
    assert_eq!(theirs["user"]["name"], "Berk");
    assert_eq!(relation(&server, id_a, id_b).await, Some("friend"));
    assert_eq!(relation(&server, id_b, id_a).await, Some("friend"));
}

#[tokio::test]
async fn request_finds_the_name_by_name_key() {
    let server = TestServer::start().await;
    let (token, me) = server.register("Can").await;
    let (_, ayse) = server.register("Ayşe").await;
    let (_, irem) = server.register("İrem").await;
    let mut socket = server.ws(&token).await;
    socket.next_event("init").await;
    assert_eq!(
        request(&mut socket, "AYŞE").await,
        result(true, "Ayşe kullanıcısına arkadaşlık isteği gönderildi.")
    );
    assert_eq!(
        request(&mut socket, "IREM").await,
        result(true, "İrem kullanıcısına arkadaşlık isteği gönderildi.")
    );
    assert_eq!(relation(&server, me, ayse).await, Some("outgoing"));
    assert_eq!(relation(&server, me, irem).await, Some("outgoing"));
}

#[tokio::test]
async fn request_errors() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, _)) = pair(&server, "Ayse", "Berk").await;
    assert_eq!(
        request(&mut a, "Nobody").await,
        result(false, "Bu isimde bir kullanıcı bulunamadı.")
    );
    assert_eq!(
        request(&mut a, "ayse").await,
        result(false, "Kendine arkadaşlık isteği gönderemezsin.")
    );
    request(&mut a, "Berk").await;
    assert_eq!(
        request(&mut a, "Berk").await,
        result(false, "Berk kullanıcısına zaten istek gönderdin.")
    );
    b.send(json!({ "type": "friendRespond", "userId": id_a, "accept": true }))
        .await;
    b.next_event("friendUpdate").await;
    assert_eq!(
        request(&mut a, "Berk").await,
        result(false, "Berk zaten arkadaşın.")
    );
}

#[tokio::test]
async fn mutual_request_makes_friends() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, id_b)) = pair(&server, "Ayse", "Berk").await;
    request(&mut a, "Berk").await;
    assert_eq!(
        request(&mut b, "Ayse").await,
        result(true, "Ayse ile artık arkadaşsınız!")
    );
    assert_eq!(relation(&server, id_a, id_b).await, Some("friend"));
    // A saw the outgoing request, then the acceptance.
    assert_eq!(a.next_event("friendUpdate").await["relation"], "outgoing");
    let accepted = a.next_event("friendUpdate").await;
    assert_eq!(accepted["relation"], "friend");
    assert_eq!(accepted["accepted"], "Berk");
    assert_eq!(b.next_event("friendUpdate").await["relation"], "friend");
}

#[tokio::test]
async fn decline_and_cancel_delete_the_row() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, id_b)) = pair(&server, "Ayse", "Berk").await;

    request(&mut a, "Berk").await;
    b.send(json!({ "type": "friendRespond", "userId": id_a, "accept": false }))
        .await;
    let ours = gone_update(&mut a).await;
    assert_eq!(ours["userId"], id_b);
    assert!(ours.get("user").is_none());
    assert_eq!(gone_update(&mut b).await["userId"], id_a);
    assert_eq!(relation(&server, id_a, id_b).await, None);

    request(&mut a, "Berk").await;
    a.send(json!({ "type": "friendRespond", "userId": id_b, "accept": false }))
        .await;
    assert_eq!(gone_update(&mut a).await["userId"], id_b);
    assert_eq!(gone_update(&mut b).await["userId"], id_a);
    assert_eq!(relation(&server, id_a, id_b).await, None);
}

#[tokio::test]
async fn remove_friend() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, id_b)) = pair(&server, "Ayse", "Berk").await;
    server.insert_friendship(id_a, id_b, "accepted").await;
    a.send(json!({ "type": "friendRemove", "userId": id_b }))
        .await;
    assert_eq!(gone_update(&mut a).await["userId"], id_b);
    assert_eq!(gone_update(&mut b).await["userId"], id_a);
    assert_eq!(relation(&server, id_a, id_b).await, None);
}

#[tokio::test]
async fn only_the_receiver_can_accept() {
    let server = TestServer::start().await;
    let ((mut a, id_a), (mut b, id_b)) = pair(&server, "Ayse", "Berk").await;
    request(&mut a, "Berk").await;
    a.next_event("friendUpdate").await;
    b.next_event("friendUpdate").await;
    // The requester cannot accept their own request.
    a.send(json!({ "type": "friendRespond", "userId": id_b, "accept": true }))
        .await;
    a.no_event("friendUpdate", 300).await;
    b.no_event("friendUpdate", 100).await;
    assert_eq!(relation(&server, id_a, id_b).await, Some("outgoing"));
    assert_eq!(relation(&server, id_b, id_a).await, Some("incoming"));
    // Accepting what was never asked does nothing either.
    let (_, id_c) = server.register("Cem").await;
    b.send(json!({ "type": "friendRespond", "userId": id_c, "accept": true }))
        .await;
    b.no_event("friendUpdate", 300).await;
}
