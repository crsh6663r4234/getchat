//! Uploads (docs/PROTOCOL.md): `POST /api/upload` and `GET /uploads/*`.

use super::accounts::{fresh_ip, sign_up};
use super::*;
use crate::uploads::{upload_exists, MAX_UPLOAD};
use reqwest::StatusCode;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Signs a user up and returns the session token.
async fn token(server: &TestServer) -> String {
    sign_up(server, "Deniz").await["token"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Uploads `body` as the file `file_name` (sent as given in `X-File-Name`).
async fn upload(
    server: &TestServer,
    token: Option<&str>,
    file_name: &str,
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let mut request = server
        .client()
        .post(format!("{}/api/upload", server.base()))
        .header("X-Forwarded-For", fresh_ip())
        .header("X-File-Name", file_name)
        .body(body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    (status, response.json().await.unwrap())
}

async fn upload_ok(server: &TestServer, file_name: &str, body: &[u8]) -> Value {
    let token = token(server).await;
    let (status, answer) = upload(server, Some(&token), file_name, body.to_vec()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}

async fn get(server: &TestServer, url: &str) -> reqwest::Response {
    server
        .client()
        .get(format!("{}{url}", server.base()))
        .send()
        .await
        .unwrap()
}

fn files_in(server: &TestServer) -> Vec<String> {
    match std::fs::read_dir(server.attachment_dir()) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[tokio::test]
async fn upload_roundtrip_png_is_inline() {
    let server = TestServer::start().await;
    let png = [0x89, b'P', b'N', b'G', 1, 2, 3, 4, 5];
    let answer = upload_ok(&server, "kedi.png", &png).await;
    let url = answer["url"].as_str().unwrap();
    assert!(text::is_upload_url(url), "{url}");
    assert!(url.ends_with(".png"));
    assert_eq!(answer["name"], "kedi.png");
    assert_eq!(answer["size"], png.len());
    assert_eq!(answer["type"], "image/png");
    assert!(upload_exists(server.state(), url));

    // No session is needed to read, and the name is unguessable.
    let response = get(&server, url).await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(
        headers["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'"
    );
    assert!(headers.get("content-disposition").is_none());
    assert_eq!(response.bytes().await.unwrap().as_ref(), png);
    assert!(files_in(&server)
        .iter()
        .all(|name| !name.ends_with(".part")));
}

#[tokio::test]
async fn upload_pdf_is_an_attachment() {
    let server = TestServer::start().await;
    let answer = upload_ok(&server, "belge.pdf", b"%PDF-1.4").await;
    assert_eq!(answer["type"], "application/pdf");
    let response = get(&server, answer["url"].as_str().unwrap()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/pdf");
    assert_eq!(response.headers()["content-disposition"], "attachment");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn upload_keeps_a_safe_extension_only() {
    let server = TestServer::start().await;
    let token = token(&server).await;
    let octet = "application/octet-stream";
    let mut count = 0;
    for (sent, name, extension, content_type) in [
        ("..%2F..%2Fx.EXE", "x.EXE", Some(".exe"), octet),
        ("a.tar.gz", "a.tar.gz", Some(".gz"), octet),
        ("noext", "noext", None, octet),
        (
            "C%3A%5Cdir%5Cfoto.JPG",
            "foto.JPG",
            Some(".jpg"),
            "image/jpeg",
        ),
        ("x.waytoolongext", "x.waytoolongext", None, octet),
        ("x.t%C3%BCr", "x.tür", None, octet),
        (
            "not.txt",
            "not.txt",
            Some(".txt"),
            "text/plain; charset=utf-8",
        ),
    ] {
        let (status, answer) = upload(&server, Some(&token), sent, b"abc".to_vec()).await;
        assert_eq!(status, StatusCode::OK, "{sent}: {answer}");
        assert_eq!(answer["name"], name, "{sent}");
        assert_eq!(answer["type"], content_type, "{sent}");
        let url = answer["url"].as_str().unwrap();
        let stored = url.strip_prefix("/uploads/").unwrap();
        assert_eq!(stored.len(), 32 + extension.map_or(0, str::len), "{sent}");
        if let Some(extension) = extension {
            assert!(stored.ends_with(extension), "{sent}: {stored}");
        }
        count += 1;
    }
    // Nothing but the stored names is in the folder.
    assert_eq!(files_in(&server).len(), count);
}

#[tokio::test]
async fn upload_decodes_the_file_name() {
    let server = TestServer::start().await;
    let answer = upload_ok(&server, "%C3%A7i%C3%A7ek.png", b"abc").await;
    assert_eq!(answer["name"], "çiçek.png");
}

#[tokio::test]
async fn upload_requires_a_session() {
    let server = TestServer::start().await;
    let (status, _) = upload(&server, None, "a.png", b"abc".to_vec()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = upload(&server, Some("nope"), "a.png", b"abc".to_vec()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(files_in(&server).is_empty());
}

#[tokio::test]
async fn upload_empty_is_400() {
    let server = TestServer::start().await;
    let token = token(&server).await;
    let (status, answer) = upload(&server, Some(&token), "a.png", Vec::new()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "Dosya boş.");
    assert!(files_in(&server).is_empty());
}

/// Sends a request head and then `send_body` over a raw connection, so the
/// test never holds the body; the whole answer as text.
async fn raw_upload(server: &TestServer, token: &str, framing: &str, body: Chunks) -> String {
    let address = server.base().trim_start_matches("http://").to_owned();
    let stream = tokio::net::TcpStream::connect(&address).await.unwrap();
    let (mut read, mut write) = stream.into_split();
    let reader = tokio::spawn(async move {
        let mut answer = Vec::new();
        // The server may close while the rest is still being sent.
        let _ = read.read_to_end(&mut answer).await;
        answer
    });
    let head = format!(
        "POST /api/upload HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         X-Forwarded-For: {}\r\nX-File-Name: big.bin\r\n{framing}\r\n\
         Connection: close\r\n\r\n",
        fresh_ip()
    );
    write.write_all(head.as_bytes()).await.unwrap();
    match body {
        Chunks::Plain(length) => {
            let chunk = vec![0u8; 1024 * 1024];
            let mut left = length;
            while left > 0 {
                let size = left.min(chunk.len() as u64) as usize;
                if write.write_all(&chunk[..size]).await.is_err() {
                    break;
                }
                left -= size as u64;
            }
        }
        Chunks::Chunked(count) => {
            let mut chunk = b"100000\r\n".to_vec();
            chunk.extend(vec![0u8; 0x100000]);
            chunk.extend(b"\r\n");
            for _ in 0..count {
                if write.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = write.write_all(b"0\r\n\r\n").await;
        }
    }
    let _ = write.flush().await;
    String::from_utf8_lossy(&reader.await.unwrap()).into_owned()
}

enum Chunks {
    /// This many zero bytes under a `Content-Length`.
    Plain(u64),
    /// This many 1 MiB chunks, `Transfer-Encoding: chunked`.
    Chunked(usize),
}

#[tokio::test]
async fn upload_over_the_limit_is_413_and_leaves_no_file() {
    let server = TestServer::start().await;
    let token = token(&server).await;
    let length = MAX_UPLOAD + 1;
    let answer = raw_upload(
        &server,
        &token,
        &format!("Content-Length: {length}"),
        Chunks::Plain(length),
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(answer.contains("Dosya çok büyük (en fazla 100 MB)."));
    assert!(files_in(&server).is_empty(), "{:?}", files_in(&server));
}

#[tokio::test]
async fn upload_without_a_length_over_the_limit_is_413_and_leaves_no_file() {
    // A chunked body has no Content-Length to refuse early: the count must.
    let server = TestServer::start().await;
    let token = token(&server).await;
    let answer = raw_upload(
        &server,
        &token,
        "Transfer-Encoding: chunked",
        Chunks::Chunked(101),
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(files_in(&server).is_empty(), "{:?}", files_in(&server));
}

#[tokio::test]
async fn uploads_support_range_requests() {
    let server = TestServer::start().await;
    let answer = upload_ok(&server, "clip.mp4", b"0123456789").await;
    let response = server
        .client()
        .get(format!(
            "{}{}",
            server.base(),
            answer["url"].as_str().unwrap()
        ))
        .header("Range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-type"], "video/mp4");
    assert_eq!(response.headers()["content-range"], "bytes 0-3/10");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert_eq!(response.bytes().await.unwrap().as_ref(), b"0123");
}

#[tokio::test]
async fn uploads_reject_traversal_and_unknown_names() {
    let server = TestServer::start().await;
    let answer = upload_ok(&server, "a.png", b"abc").await;
    let url = answer["url"].as_str().unwrap();
    let upper = url.to_uppercase().replace("/UPLOADS/", "/uploads/");
    for path in [
        "/uploads/..%2fx".to_owned(),
        "/uploads/%2e%2e%2fmuhabbet.sqlite".to_owned(),
        "/uploads/..".to_owned(),
        format!("/uploads/{}.png", "0".repeat(32)),
        format!("/uploads/{}", "0".repeat(31)),
        format!("{url}/"),
        format!("{url}.part"),
        upper,
    ] {
        let response = get(&server, &path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    assert!(!upload_exists(
        server.state(),
        &format!("/uploads/{}", "0".repeat(32))
    ));
    assert!(!upload_exists(server.state(), "/uploads/../x"));
    assert_eq!(get(&server, url).await.status(), StatusCode::OK);
}
