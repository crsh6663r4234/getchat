//! Accounts without passwords (docs/PROTOCOL.md): sign-up, the recovery
//! key, sessions, and the client address the sign-up and key-login limits
//! count by.

use super::*;
use crate::{
    accounts::{numbered_name, user_by_token},
    startup::serve_standalone,
};
use serde_json::{json, Value};
use std::{
    net::IpAddr,
    sync::atomic::{AtomicU32, Ordering},
};

const PALETTE: [&str; 8] = [
    "#e8590c", "#2f9e44", "#1971c2", "#c2255c", "#7048e8", "#0c8599", "#e67700", "#5c940d",
];

/// A forwarded client address no other request of this test binary uses,
/// so tests that are not about the limits never meet one.
pub(super) fn fresh_ip() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("198.18.{}.{}", (n >> 8) & 0xff, n & 0xff)
}

/// `POST path` from the forwarded client address `ip`, with the session
/// `token` when given; the answer's status and JSON.
async fn post(
    server: &TestServer,
    path: &str,
    ip: &str,
    token: Option<&str>,
    body: Value,
) -> (reqwest::StatusCode, Value) {
    let mut request = server
        .client()
        .post(format!("{}{path}", server.base()))
        .header("X-Forwarded-For", ip)
        .json(&body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

/// `GET /api/me` with the session `token` when given.
async fn me(server: &TestServer, token: Option<&str>) -> (reqwest::StatusCode, Value) {
    let mut request = server.client().get(format!("{}/api/me", server.base()));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

/// `POST /api/register` from a fresh client address.
async fn register(server: &TestServer, body: Value) -> (reqwest::StatusCode, Value) {
    post(server, "/api/register", &fresh_ip(), None, body).await
}

/// Signs `name` up; the answer must be 200.
pub(super) async fn sign_up(server: &TestServer, name: &str) -> Value {
    let (status, answer) = register(server, json!({ "name": name })).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    answer
}

async fn recover(server: &TestServer, ip: &str, key: Value) -> (reqwest::StatusCode, Value) {
    post(server, "/api/recover", ip, None, json!({ "key": key })).await
}

fn is_lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `key` is a recovery key of user `id`: `MUH1-<id>-` and 26
/// characters of lowercase base32.
fn is_key_of(key: &str, id: i64) -> bool {
    key.strip_prefix(&format!("MUH1-{id}-"))
        .is_some_and(|secret| {
            secret.len() == 26
                && secret
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'z' | b'2'..=b'7'))
        })
}

fn keys_of(answer: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = answer
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

async fn user_count(server: &TestServer) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&server.state().db)
        .await
        .unwrap()
}

fn too_many_attempts() -> Value {
    json!({"error": "Çok fazla deneme. Biraz sonra tekrar dene."})
}

#[tokio::test]
async fn register_returns_token_key_and_user() {
    let server = TestServer::start().await;
    let before = now_ms();
    let answer = sign_up(&server, "Ayşe").await;
    let after = now_ms();

    assert_eq!(keys_of(&answer), ["recoveryKey", "token", "user"]);
    let token = answer["token"].as_str().unwrap();
    assert_eq!(token.len(), 64, "{token}");
    assert!(is_lower_hex(token), "{token}");
    let user = &answer["user"];
    let id = user["id"].as_i64().unwrap();
    assert!(id > 0);
    let key = answer["recoveryKey"].as_str().unwrap();
    assert!(is_key_of(key, id), "{key}");
    let color = user["color"].as_str().unwrap();
    assert!(
        color.len() == 7 && color.starts_with('#') && is_lower_hex(&color[1..]),
        "{color}"
    );
    let created_at = user["createdAt"].as_i64().unwrap();
    assert!((before..=after).contains(&created_at), "{created_at}");
    assert_eq!(
        user,
        &json!({
            "id": id,
            "name": "Ayşe",
            "color": color,
            "avatar": null,
            "about": "",
            "customStatus": "",
            "status": "online",
            "createdAt": created_at,
        })
    );
}

#[tokio::test]
async fn register_uniquifies_by_name_key() {
    let server = TestServer::start().await;
    for (typed, given) in [
        ("Ayşe", "Ayşe"),
        ("ayşe", "ayşe2"),
        ("AYŞE", "AYŞE3"),
        // Dotted and dotless i are one letter: İrem, irem and IREM are one name.
        ("İrem", "İrem"),
        ("irem", "irem2"),
        ("IREM", "IREM3"),
        // The number replaces the end of a name that is already 24 long.
        ("abcdefghijklmnopqrstuvwx", "abcdefghijklmnopqrstuvwx"),
        ("abcdefghijklmnopqrstuvwx", "abcdefghijklmnopqrstuvw2"),
    ] {
        let answer = sign_up(&server, typed).await;
        assert_eq!(answer["user"]["name"], given, "{typed}");
    }
}

#[test]
fn numbered_names_stay_within_24_characters() {
    assert_eq!(numbered_name("ayşe", 2), "ayşe2");
    assert_eq!(
        numbered_name("abcdefghijklmnopqrstuvwx", 2),
        "abcdefghijklmnopqrstuvw2"
    );
    assert_eq!(
        numbered_name("abcdefghijklmnopqrstuvwx", 10),
        "abcdefghijklmnopqrstuv10"
    );
    // Characters, not bytes.
    assert_eq!(
        numbered_name(&"ğ".repeat(24), 3),
        format!("{}3", "ğ".repeat(23))
    );
}

#[tokio::test]
async fn register_rejects_bad_names() {
    let server = TestServer::start().await;
    let too_short = json!({"error": "Ad en az 2 harf olmalı."});
    let no_space_or_at = json!({"error": "Adda boşluk veya @ olamaz."});
    for (body, error) in [
        (json!({"name": "a"}), &too_short),
        // What `clean` removes does not count.
        (json!({"name": "  a\u{7}  "}), &too_short),
        (json!({}), &too_short),
        (json!({"name": "iki kelime"}), &no_space_or_at),
        (json!({"name": "x@y"}), &no_space_or_at),
        (json!({"name": "sekme\tvar"}), &no_space_or_at),
    ] {
        let (status, answer) = register(&server, body.clone()).await;
        assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(&answer, error, "{body}");
    }
    assert_eq!(user_count(&server).await, 0);
}

#[tokio::test]
async fn register_cuts_long_names_to_24() {
    let server = TestServer::start().await;
    let answer = sign_up(&server, &"çok".repeat(10)).await;
    assert_eq!(answer["user"]["name"], "çok".repeat(8));
    // The rules apply to the cut name: the space was cut off.
    let answer = sign_up(&server, "abcdefghijklmnopqrstuvwxyz kelime").await;
    assert_eq!(answer["user"]["name"], "abcdefghijklmnopqrstuvwx");
}

#[tokio::test]
async fn register_uses_given_color_or_a_palette_color() {
    let server = TestServer::start().await;
    for (name, color) in [("renkli", "#123abc"), ("RENKLİ", "#ABCdef")] {
        let (status, answer) = register(&server, json!({"name": name, "color": color})).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
        assert_eq!(answer["user"]["color"], color);
    }
    for (index, color) in [
        Value::Null,
        json!("red"),
        json!("#12345"),
        json!("#1234567"),
        json!("#12345g"),
        json!(123456),
    ]
    .into_iter()
    .enumerate()
    {
        let (status, answer) = register(
            &server,
            json!({"name": format!("paletli{index}"), "color": color}),
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
        let chosen = answer["user"]["color"].as_str().unwrap();
        assert!(PALETTE.contains(&chosen), "{color} gave {chosen}");
    }
}

#[tokio::test]
async fn invite_code_enforced_when_set() {
    let server = TestServer::start_with(|state| state.invite_code = Some("davet".into())).await;
    for body in [
        json!({"name": "misafir"}),
        json!({"name": "misafir", "invite": "yanlış"}),
        json!({"name": "misafir", "invite": "DAVET"}),
        json!({"name": "misafir", "invite": 7}),
    ] {
        let (status, answer) = register(&server, body.clone()).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
        assert_eq!(answer, json!({"error": "Davet kodu yanlış."}), "{body}");
    }
    assert_eq!(user_count(&server).await, 0);

    let (status, answer) = register(&server, json!({"name": "misafir", "invite": "davet"})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    // Like the code read from GHOSTCHAT_INVITE_CODE, the given one is trimmed.
    let (status, answer) = register(&server, json!({"name": "ikinci", "invite": " davet\n"})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn recover_with_key_gives_a_new_session() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let first = signed_up["token"].as_str().unwrap();

    let (status, recovered) = recover(&server, &fresh_ip(), signed_up["recoveryKey"].clone()).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{recovered}");
    assert_eq!(keys_of(&recovered), ["token", "user"]);
    let second = recovered["token"].as_str().unwrap();
    assert!(second.len() == 64 && is_lower_hex(second), "{second}");
    assert_ne!(second, first);
    assert_eq!(recovered["user"], signed_up["user"]);
    // A pasted key may come with whitespace around it.
    let padded = format!(" {}\n", signed_up["recoveryKey"].as_str().unwrap());
    let (status, _) = recover(&server, &fresh_ip(), json!(padded)).await;
    assert_eq!(status, reqwest::StatusCode::OK);

    // The sign-up session keeps working next to the new ones.
    for token in [first, second] {
        let (status, answer) = me(&server, Some(token)).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
        assert_eq!(answer["user"], signed_up["user"]);
    }
}

#[tokio::test]
async fn recover_rejects_wrong_or_malformed_key() {
    let server = TestServer::start().await;
    let ayse = sign_up(&server, "Ayşe").await;
    let mehmet = sign_up(&server, "Mehmet").await;
    let key = ayse["recoveryKey"].as_str().unwrap();
    let id = ayse["user"]["id"].as_i64().unwrap();
    let mehmet_id = mehmet["user"]["id"].as_i64().unwrap();
    let secret = key.rsplit('-').next().unwrap();
    let other_secret = if secret.starts_with('a') { "b" } else { "a" }.repeat(26);
    for wrong in [
        // Well formed, but not the key.
        json!(format!("MUH1-{id}-{other_secret}")),
        json!(format!("MUH1-{mehmet_id}-{secret}")),
        json!(format!("MUH1-999999-{secret}")),
        // Not of the form MUH1-<id>-<26 lowercase base32>.
        json!(key.to_uppercase()),
        json!(format!("MUH2-{id}-{secret}")),
        json!(format!("MUH1-0{id}-{secret}")),
        json!(format!("MUH1-+{id}-{secret}")),
        json!(format!("MUH1--{secret}")),
        json!(format!("MUH1-{id}-{}", &secret[..25])),
        json!(format!("MUH1-{id}-{secret}a")),
        json!(format!("MUH1-{id}-{}1", &secret[..25])),
        json!(format!("{key}-")),
        json!(""),
        json!("nope"),
        json!(42),
        Value::Null,
    ] {
        let (status, answer) = recover(&server, &fresh_ip(), wrong.clone()).await;
        assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{wrong}");
        assert_eq!(answer, json!({"error": "Anahtar geçersiz."}), "{wrong}");
    }
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert_eq!(sessions, 2, "only the two sign-up sessions");
}

#[tokio::test]
async fn recover_limited_after_10_failures_per_ip() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let key = signed_up["recoveryKey"].as_str().unwrap();
    let id = signed_up["user"]["id"].as_i64().unwrap();
    let wrong = format!("MUH1-{id}-{}", "a".repeat(26));
    assert_ne!(wrong, key);
    let ip = "203.0.113.7";
    // Wrong and malformed keys both count.
    for attempt in 0..10 {
        let tried = if attempt % 2 == 0 {
            wrong.as_str()
        } else {
            "nope"
        };
        let (status, answer) = recover(&server, ip, json!(tried)).await;
        assert_eq!(
            status,
            reqwest::StatusCode::UNAUTHORIZED,
            "{attempt}: {answer}"
        );
    }
    let (status, answer) = recover(&server, ip, json!(key)).await;
    assert_eq!(status, reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer, too_many_attempts());

    let (status, answer) = recover(&server, "203.0.113.8", json!(key)).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn register_limit_is_per_forwarded_ip() {
    let server = TestServer::start().await;
    for index in 0..10 {
        let (status, answer) = post(
            &server,
            "/api/register",
            "203.0.113.1",
            None,
            json!({"name": format!("kisi{index}")}),
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::OK, "{index}: {answer}");
    }
    let (status, answer) = post(
        &server,
        "/api/register",
        "203.0.113.1",
        None,
        json!({"name": "kisi10"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer, too_many_attempts());

    let (status, answer) = post(
        &server,
        "/api/register",
        "203.0.113.2",
        None,
        json!({"name": "kisi11"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn standalone_server_gives_sign_up_the_client_address() {
    // The exe serves through `serve_standalone`, not `serve`: without the TCP
    // peer there, every sign-up would fail.
    let server = TestServer::start().await;
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let (control, mut signals) = self_update::ServeControl::new();
    let state = server.state().clone();
    let serving = tokio::spawn(async move { serve_standalone(addr, state, &mut signals).await });
    control.listening().await;
    let response = server
        .client()
        .post(format!("http://{addr}/api/register"))
        .header("X-Forwarded-For", fresh_ip())
        .json(&json!({"name": "Ayşe"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    serving.abort();
}

#[test]
fn client_ip_rules() {
    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_static(value));
        }
        headers
    }
    let peer = |address: &str| -> SocketAddr { address.parse().unwrap() };
    let ip = |address: &str| -> IpAddr { address.parse().unwrap() };
    let forwarded = headers(&[("x-forwarded-for", "198.51.100.1, 198.51.100.2")]);

    // A public peer is the client, whatever it forwards.
    assert_eq!(
        client_ip(peer("203.0.113.9:4000"), &forwarded),
        ip("203.0.113.9")
    );
    assert_eq!(
        client_ip(peer("172.32.0.1:4000"), &forwarded),
        ip("172.32.0.1")
    );
    assert_eq!(
        client_ip(peer("[2001:db8::1]:4000"), &forwarded),
        ip("2001:db8::1")
    );
    // A proxy or tunnel on a loopback or private address: the last forwarded one.
    for proxy in [
        "127.0.0.1:4000",
        "10.0.0.5:4000",
        "172.16.3.4:4000",
        "192.168.1.20:4000",
        "169.254.10.1:4000",
        "[::1]:4000",
        "[fd12:3456::1]:4000",
        "[fe80::1]:4000",
        "[::ffff:127.0.0.1]:4000",
        "[::ffff:10.0.0.5]:4000",
    ] {
        assert_eq!(
            client_ip(peer(proxy), &forwarded),
            ip("198.51.100.2"),
            "{proxy}"
        );
    }
    let loopback = peer("127.0.0.1:4000");
    // The last valid one, also across several header lines.
    assert_eq!(
        client_ip(
            loopback,
            &headers(&[("x-forwarded-for", "198.51.100.1, unknown")])
        ),
        ip("198.51.100.1")
    );
    assert_eq!(
        client_ip(
            loopback,
            &headers(&[
                ("x-forwarded-for", "198.51.100.1"),
                ("x-forwarded-for", "2001:db8::7")
            ])
        ),
        ip("2001:db8::7")
    );
    // Else CF-Connecting-IP, else X-Real-IP.
    assert_eq!(
        client_ip(loopback, &headers(&[("cf-connecting-ip", "198.51.100.3")])),
        ip("198.51.100.3")
    );
    assert_eq!(
        client_ip(loopback, &headers(&[("x-real-ip", "198.51.100.4")])),
        ip("198.51.100.4")
    );
    assert_eq!(
        client_ip(
            loopback,
            &headers(&[
                ("x-real-ip", "198.51.100.4"),
                ("cf-connecting-ip", "198.51.100.3"),
                ("x-forwarded-for", "198.51.100.2"),
            ])
        ),
        ip("198.51.100.2")
    );
    assert_eq!(
        client_ip(
            loopback,
            &headers(&[
                ("x-forwarded-for", "nonsense"),
                ("x-real-ip", "198.51.100.4"),
                ("cf-connecting-ip", "198.51.100.3"),
            ])
        ),
        ip("198.51.100.3")
    );
    // Nothing usable: the peer.
    assert_eq!(
        client_ip(
            loopback,
            &headers(&[
                ("x-forwarded-for", "unknown, 999.1.1.1"),
                ("cf-connecting-ip", "nope"),
                ("x-real-ip", ""),
            ])
        ),
        ip("127.0.0.1")
    );
    assert_eq!(client_ip(loopback, &HeaderMap::new()), ip("127.0.0.1"));
}

#[tokio::test]
async fn me_returns_the_self_view() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let token = signed_up["token"].as_str().unwrap();
    let (status, answer) = me(&server, Some(token)).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({ "user": signed_up["user"] }));

    // Oneself sees the chosen status and the custom status, even invisible.
    sqlx::query(
        "UPDATE users SET status_pref = 'invisible', custom_status = 'Toplantıda', about = 'Merhaba' WHERE id = ?",
    )
    .bind(signed_up["user"]["id"].as_i64().unwrap())
    .execute(&server.state().db)
    .await
    .unwrap();
    let (_, answer) = me(&server, Some(token)).await;
    let mut expected = signed_up["user"].clone();
    expected["status"] = json!("invisible");
    expected["customStatus"] = json!("Toplantıda");
    expected["about"] = json!("Merhaba");
    assert_eq!(answer, json!({ "user": expected }));
}

#[tokio::test]
async fn me_without_token_is_401_in_turkish() {
    let server = TestServer::start().await;
    let invalid = json!({"error": "Oturum geçersiz."});
    let (status, answer) = me(&server, None).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(answer, invalid);
    let (status, answer) = me(&server, Some(&"0".repeat(64))).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(answer, invalid);
    for authorization in ["Basic YWxpOmFsaQ==", "Bearer", "Bearer "] {
        let response = server
            .client()
            .get(format!("{}/api/me", server.base()))
            .header("Authorization", authorization)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::UNAUTHORIZED,
            "{authorization}"
        );
        assert_eq!(response.json::<Value>().await.unwrap(), invalid);
    }
    // The other calls that need a session answer the same.
    for path in ["/api/logout", "/api/me/recovery-key"] {
        let (status, answer) = post(&server, path, &fresh_ip(), None, json!({})).await;
        assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer, invalid, "{path}");
    }
}

#[tokio::test]
async fn logout_invalidates_only_that_session() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let first = signed_up["token"].as_str().unwrap();
    let (_, recovered) = recover(&server, &fresh_ip(), signed_up["recoveryKey"].clone()).await;
    let second = recovered["token"].as_str().unwrap();

    let (status, answer) = post(&server, "/api/logout", &fresh_ip(), Some(first), json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"ok": true}));

    let (status, _) = me(&server, Some(first)).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    let (status, answer) = me(&server, Some(second)).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    // The session lookup of the WebSocket agrees.
    let db = &server.state().db;
    assert!(user_by_token(db, first).await.is_none());
    let user = user_by_token(db, second).await.unwrap();
    assert_eq!(user.id, signed_up["user"]["id"].as_i64().unwrap());
    assert_eq!(user.name_key, "ayşe");
    // That session is gone, so a second logout with it has no session.
    let (status, _) = post(&server, "/api/logout", &fresh_ip(), Some(first), json!({})).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn rotating_the_key_invalidates_the_old_key_and_keeps_sessions() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let token = signed_up["token"].as_str().unwrap();
    let old_key = signed_up["recoveryKey"].as_str().unwrap();
    let id = signed_up["user"]["id"].as_i64().unwrap();

    let (status, answer) = post(
        &server,
        "/api/me/recovery-key",
        &fresh_ip(),
        Some(token),
        json!({}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    assert_eq!(keys_of(&answer), ["recoveryKey"]);
    let new_key = answer["recoveryKey"].as_str().unwrap();
    assert!(is_key_of(new_key, id), "{new_key}");
    assert_ne!(new_key, old_key);

    let (status, answer) = recover(&server, &fresh_ip(), json!(old_key)).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(answer, json!({"error": "Anahtar geçersiz."}));
    let (status, answer) = recover(&server, &fresh_ip(), json!(new_key)).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
    let (status, answer) = me(&server, Some(token)).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
}

/// Every value of every row of every table, as SQLite's `quote()` writes it.
async fn every_stored_value(db: &SqlitePool) -> Vec<String> {
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(db)
            .await
            .unwrap();
    let mut values = Vec::new();
    for table in tables {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(&table)
            .fetch_all(db)
            .await
            .unwrap();
        for column in columns {
            let column_values: Vec<String> =
                sqlx::query_scalar(&format!("SELECT quote(\"{column}\") FROM \"{table}\""))
                    .fetch_all(db)
                    .await
                    .unwrap();
            values.extend(column_values);
        }
    }
    values
}

#[tokio::test]
async fn tokens_and_keys_are_not_stored_in_clear() {
    let server = TestServer::start().await;
    let signed_up = sign_up(&server, "Ayşe").await;
    let first_token = signed_up["token"].as_str().unwrap().to_owned();
    let first_key = signed_up["recoveryKey"].as_str().unwrap().to_owned();
    let (_, recovered) = recover(&server, &fresh_ip(), json!(first_key)).await;
    let second_token = recovered["token"].as_str().unwrap().to_owned();
    let (_, rotated) = post(
        &server,
        "/api/me/recovery-key",
        &fresh_ip(),
        Some(&first_token),
        json!({}),
    )
    .await;
    let second_key = rotated["recoveryKey"].as_str().unwrap().to_owned();

    let stored = every_stored_value(&server.state().db).await;
    assert!(stored.len() > 10, "the scan reads the tables");
    let secrets = [&first_token, &second_token, &first_key, &second_key];
    for secret in secrets {
        // The key's random part alone must not be there either.
        let random_part = secret.rsplit('-').next().unwrap();
        for value in &stored {
            assert!(
                !value.contains(random_part),
                "{secret} is stored in clear: {value}"
            );
        }
    }

    // Sessions keep the SHA-256 of their token, the user an Argon2id hash
    // (default parameters) of the current key.
    let mut hashes: Vec<String> = sqlx::query_scalar("SELECT token_hash FROM sessions")
        .fetch_all(&server.state().db)
        .await
        .unwrap();
    hashes.sort();
    let mut expected = vec![session_hash(&first_token), session_hash(&second_token)];
    expected.sort();
    assert_eq!(hashes, expected);
    let recovery_hash: String = sqlx::query_scalar("SELECT recovery_hash FROM users")
        .fetch_one(&server.state().db)
        .await
        .unwrap();
    assert!(
        recovery_hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{recovery_hash}"
    );
}

#[tokio::test]
async fn concurrent_wrong_keys_get_at_most_ten_failures() {
    // Each attempt takes its place in the limit before the slow key check,
    // so attempts sent at the same time cannot all slip past the limit.
    let server = TestServer::start().await;
    let id = sign_up(&server, "Ayşe").await["user"]["id"]
        .as_i64()
        .unwrap();
    let wrong = format!("MUH1-{id}-{}", "a".repeat(26));
    let mut attempts = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let request = server
            .client()
            .post(format!("{}/api/recover", server.base()))
            .header("X-Forwarded-For", "203.0.113.20")
            .json(&json!({ "key": wrong }));
        attempts.spawn(async move { request.send().await.unwrap().status() });
    }
    let (mut unauthorized, mut limited) = (0, 0);
    while let Some(status) = attempts.join_next().await {
        match status.unwrap() {
            reqwest::StatusCode::UNAUTHORIZED => unauthorized += 1,
            reqwest::StatusCode::TOO_MANY_REQUESTS => limited += 1,
            other => panic!("{other}"),
        }
    }
    assert_eq!((unauthorized, limited), (10, 10));
}

#[tokio::test]
async fn a_right_key_does_not_count_as_a_failure() {
    let server = TestServer::start().await;
    let key = sign_up(&server, "Ayşe").await["recoveryKey"]
        .as_str()
        .unwrap()
        .to_owned();
    let ip = "203.0.113.21";
    for attempt in 0..9 {
        let (status, answer) = recover(&server, ip, json!("nope")).await;
        assert_eq!(
            status,
            reqwest::StatusCode::UNAUTHORIZED,
            "{attempt}: {answer}"
        );
    }
    for attempt in 0..3 {
        let (status, answer) = recover(&server, ip, json!(key)).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{attempt}: {answer}");
    }
    let (status, answer) = recover(&server, ip, json!("nope")).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{answer}");
    let (status, answer) = recover(&server, ip, json!("nope")).await;
    assert_eq!(status, reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer, too_many_attempts());
}

#[tokio::test]
async fn ipv6_clients_share_the_sign_up_limit_per_64() {
    let server = TestServer::start().await;
    let sign_up_from = |ip: &'static str, index: usize| {
        let server = &server;
        async move {
            post(
                server,
                "/api/register",
                ip,
                None,
                json!({"name": format!("kisi{index}")}),
            )
            .await
        }
    };
    for index in 0..10 {
        let ip = if index % 2 == 0 {
            "2001:db8:5:6::1"
        } else {
            "2001:db8:5:6::2"
        };
        let (status, answer) = sign_up_from(ip, index).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{index}: {answer}");
    }
    let (status, answer) = sign_up_from("2001:db8:5:6:ffff::3", 10).await;
    assert_eq!(status, reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer, too_many_attempts());

    let (status, answer) = sign_up_from("2001:db8:5:7::1", 11).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn an_ipv4_mapped_address_counts_as_its_ipv4() {
    let server = TestServer::start().await;
    for attempt in 0..10 {
        let (status, answer) = recover(&server, "203.0.113.30", json!("nope")).await;
        assert_eq!(
            status,
            reqwest::StatusCode::UNAUTHORIZED,
            "{attempt}: {answer}"
        );
    }
    let (status, answer) = recover(&server, "::ffff:203.0.113.30", json!("nope")).await;
    assert_eq!(status, reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer, too_many_attempts());
}
