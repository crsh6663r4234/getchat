//! The crate's unit tests and the harness they share: a real server on a
//! loopback port with a database and an upload folder of its own.

use super::*;

mod accounts;
mod admission;
mod basics;
mod database;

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

    #[expect(dead_code, reason = "the upload tests use it")]
    pub(crate) fn attachment_dir(&self) -> &Path {
        &self.state.attachment_dir
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
