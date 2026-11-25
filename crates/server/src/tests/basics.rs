//! The routes every server answers without a session, and the text and
//! secret helpers of docs/PROTOCOL.md.

use super::*;
use crate::text::{clean, is_reaction_emoji, is_upload_url, name_key};
use serde_json::{json, Value};

async fn get_json(server: &TestServer, path: &str) -> (reqwest::StatusCode, Value) {
    let response = server
        .client()
        .get(format!("{}{path}", server.base()))
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

fn assert_protocol_cors(headers: &reqwest::header::HeaderMap) {
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert_eq!(
        headers["access-control-allow-headers"],
        "Authorization, Content-Type, X-File-Name"
    );
    assert_eq!(
        headers["access-control-allow-methods"],
        "GET, POST, OPTIONS"
    );
}

#[tokio::test]
async fn health_reports_server_version() {
    let server = TestServer::start().await;
    let (status, health) = get_json(&server, "/health").await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(
        health,
        json!({"status": "ok", "service": "ghostchat", "version": SERVER_VERSION})
    );
}

#[tokio::test]
async fn info_reports_name_version_invite_flag_and_no_ice_servers() {
    let open = TestServer::start().await;
    let (status, info) = get_json(&open, "/api/info").await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(
        info,
        json!({"name": "Muhabbet", "version": SERVER_VERSION, "inviteRequired": false, "iceServers": []})
    );

    let invite_only =
        TestServer::start_with(|state| state.invite_code = Some("davet".into())).await;
    let (_, info) = get_json(&invite_only, "/api/info").await;
    assert_eq!(
        info,
        json!({"name": "Muhabbet", "version": SERVER_VERSION, "inviteRequired": true, "iceServers": []})
    );
}

#[tokio::test]
async fn cors_preflight_answers_204() {
    let server = TestServer::start().await;
    let preflight = server
        .client()
        .request(
            reqwest::Method::OPTIONS,
            format!("{}/api/register", server.base()),
        )
        .header("Origin", "http://tauri.localhost")
        .header("Access-Control-Request-Method", "POST")
        .header(
            "Access-Control-Request-Headers",
            "authorization, content-type",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status(), reqwest::StatusCode::NO_CONTENT);
    assert_protocol_cors(preflight.headers());
    // Every other answer carries them too, so a browser may read it.
    let info = server
        .client()
        .get(format!("{}/api/info", server.base()))
        .send()
        .await
        .unwrap();
    assert_protocol_cors(info.headers());
}

#[tokio::test]
async fn unknown_route_is_404_in_turkish() {
    let server = TestServer::start().await;
    // GhostChat's API is gone like any other unknown path.
    for path in ["/v1/me", "/nope"] {
        let (status, body) = get_json(&server, path).await;
        assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body, json!({"error": "Bulunamadı."}), "{path}");
    }
}

#[test]
fn clean_strips_controls_and_cuts_by_characters() {
    assert_eq!(clean("a\u{0007}b ğğğ", 4), "ab ğ");
    assert_eq!(clean("  x  ", 10), "x");
}

#[test]
fn name_key_folds_case_and_turkish_i() {
    assert_eq!(name_key("İREM"), name_key("irem"));
    assert_eq!(name_key("IŞIL"), name_key("ışıl"));
    assert_eq!(name_key("Ayşe"), "ayşe");
}

#[test]
fn base32_matches_rfc4648() {
    assert_eq!(base32_lower(b"foobar"), "mzxw6ytboi");
}

#[test]
fn reaction_emoji_rules() {
    for emoji in ["👍", "🇹🇷", "❤️", "©"] {
        assert!(is_reaction_emoji(emoji), "{emoji:?} is a reaction emoji");
    }
    let seventeen = "👍".repeat(17);
    for text in ["a", "1", "👍 👍", seventeen.as_str()] {
        assert!(!is_reaction_emoji(text), "{text:?} is not a reaction emoji");
    }
}

#[test]
fn upload_url_shape() {
    let name = "0123456789abcdef0123456789abcdef";
    assert!(is_upload_url(&format!("/uploads/{name}")));
    assert!(is_upload_url(&format!("/uploads/{name}.png")));
    for url in [
        format!("/uploads/{}", name.to_uppercase()),
        format!("/uploads/{}", &name[..31]),
        "/uploads/../x".to_owned(),
        format!("/uploads/{name}.toolongext"),
    ] {
        assert!(!is_upload_url(&url), "{url}");
    }
}
