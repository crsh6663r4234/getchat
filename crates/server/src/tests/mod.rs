//! The crate's unit tests and the harness they share: a real server on a
//! loopback port with a database and an upload folder of its own.

use super::*;

mod accounts;
mod admission;
mod basics;
mod calls;
mod convos;
mod database;
mod friends;
mod messages;
mod uploads;
mod ws;

/// A new, empty folder in the system temp folder.
pub(crate) fn temp_dir(purpose: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("muhabbet-{purpose}-{}", random_hex(8)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A server (`serve`) on `127.0.0.1:0` with a fresh database
/// (`open_database`) and upload folder (`build_state_with_attachment_dir`)
/// in a temp folder, which is removed when the value is dropped.
pub(crate) struct TestServer {
    base: String,
    state: AppState,
    client: reqwest::Client,
    dir: PathBuf,
}

impl TestServer {
    pub(crate) async fn start() -> Self {
        Self::start_with(|_| {}).await
    }

    /// `configure` changes the state before the server starts.
    pub(crate) async fn start_with(configure: impl FnOnce(&mut AppState)) -> Self {
        let dir = temp_dir("server");
        let db = open_database(&dir.join("muhabbet.sqlite").to_string_lossy())
            .await
            .unwrap();
        let mut state = build_state_with_attachment_dir(db, dir.join("muhabbet-uploads")).await;
        // Whatever GHOSTCHAT_* variables the developer's shell has: no Redis.
        state.distributed_limiter = Ok(None);
        state.require_redis = false;
        configure(&mut state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(serve(listener, state.clone()));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        Self {
            base,
            state,
            client,
            dir,
        }
    }

    /// `http://127.0.0.1:<port>`, without a trailing slash.
    pub(crate) fn base(&self) -> String {
        self.base.clone()
    }

    pub(crate) fn client(&self) -> reqwest::Client {
        self.client.clone()
    }

    pub(crate) fn state(&self) -> &AppState {
        &self.state
    }

    pub(crate) fn attachment_dir(&self) -> &Path {
        &self.state.attachment_dir
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::{
    tungstenite::{protocol::frame::coding::CloseCode, Message},
    MaybeTlsStream, WebSocketStream,
};

impl TestServer {
    /// Signs `name` up from a client address of its own (so tests that need
    /// many users never meet the sign-up limit): the token and the user id.
    pub(crate) async fn register(&self, name: &str) -> (String, i64) {
        let answer = accounts::sign_up(self, name).await;
        (
            answer["token"].as_str().unwrap().to_owned(),
            answer["user"]["id"].as_i64().unwrap(),
        )
    }

    /// A friendship row between `a` and `b` (the smaller id goes first;
    /// `a` is the requester).
    pub(crate) async fn insert_friendship(&self, a: i64, b: i64, status: &str) {
        sqlx::query(
            "INSERT INTO friendships (a, b, status, requester, created_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(a.min(b))
        .bind(a.max(b))
        .bind(status)
        .bind(a)
        .bind(now_ms())
        .execute(&self.state.db)
        .await
        .unwrap();
    }

    /// A WebSocket to `/ws` that has not sent anything yet.
    pub(crate) async fn ws_raw(&self) -> TestSocket {
        let url = format!("ws{}/ws", self.base.strip_prefix("http").unwrap());
        let (stream, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        TestSocket { stream }
    }

    /// A WebSocket to `/ws` that has sent the auth frame for `token`.
    pub(crate) async fn ws(&self, token: &str) -> TestSocket {
        let mut socket = self.ws_raw().await;
        socket.send(json!({ "type": "auth", "token": token })).await;
        socket
    }
}

pub(crate) struct TestSocket {
    stream: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
}

impl TestSocket {
    pub(crate) async fn send(&mut self, message: Value) {
        self.stream
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    /// Sends `text` as one frame; false when the server had already gone.
    pub(crate) async fn send_text(&mut self, text: String) -> bool {
        self.stream.send(Message::text(text)).await.is_ok()
    }

    /// Waits up to 10 s for a frame whose `type` is `kind`, skipping others.
    pub(crate) async fn next_event(&mut self, kind: &str) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let frame = tokio::time::timeout_at(deadline, self.stream.next())
                .await
                .unwrap_or_else(|_| panic!("no `{kind}` event within 10 s"));
            match frame {
                Some(Ok(Message::Text(text))) => {
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if value["type"] == kind {
                        return value;
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    panic!("closed while waiting for `{kind}`: {frame:?}")
                }
                Some(Ok(_)) => {}
                other => panic!("connection ended while waiting for `{kind}`: {other:?}"),
            }
        }
    }

    /// Panics when a `kind` event arrives within `ms` milliseconds.
    pub(crate) async fn no_event(&mut self, kind: &str, ms: u64) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Some(Ok(frame))) = tokio::time::timeout_at(deadline, self.stream.next()).await
        {
            if let Message::Text(text) = frame {
                let value: Value = serde_json::from_str(&text).unwrap();
                assert!(value["type"] != kind, "unexpected `{kind}` event: {value}");
            }
        }
    }

    /// Reads until the connection ends (at most 5 s) and returns the code of
    /// the close frame the server sent, None when it sent none.
    pub(crate) async fn close_code(&mut self) -> Option<u16> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            match tokio::time::timeout_at(deadline, self.stream.next())
                .await
                .expect("the connection stayed open for 5 s")
            {
                Some(Ok(Message::Close(frame))) => return frame.map(|f| code_number(f.code)),
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    }

    /// Closes the connection from the client side.
    pub(crate) async fn close(mut self) {
        let _ = self.stream.close(None).await;
    }
}

fn code_number(code: CloseCode) -> u16 {
    u16::from(code)
}
