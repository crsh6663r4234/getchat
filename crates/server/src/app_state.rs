//! The shared server state and how it is built from the environment.

use super::*;

#[derive(Clone)]
pub struct AppState {
    pub(crate) db: SqlitePool,
    /// Where uploads are stored.
    #[cfg_attr(not(test), expect(dead_code, reason = "the upload route reads it"))]
    pub(crate) attachment_dir: PathBuf,
    /// Sign-up asks for this code when it is set (GHOSTCHAT_INVITE_CODE).
    pub(crate) invite_code: Option<String>,
    pub(crate) limiter: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
    /// Permits for Argon2 hashing and checking of recovery keys: each takes
    /// tens of milliseconds of CPU and memory, so only a few run at once.
    pub(crate) key_hashing: Arc<tokio::sync::Semaphore>,
    pub(crate) distributed_limiter: Result<Option<ratelimit::RateLimiter>, ratelimit::LimitError>,
    /// GHOSTCHAT_REQUIRE_REDIS=1, read once at startup.
    pub(crate) require_redis: bool,
    /// The WebSocket timings of `/ws`.
    #[expect(dead_code, reason = "the WebSocket route reads it")]
    pub(crate) keepalive: Keepalive,
}

/// Server-side WebSocket timings. Tunnels such as Cloudflare close a
/// WebSocket that carries nothing for about 100 s, so the server pings every
/// `interval`, and closes a socket that has sent nothing (not even a pong)
/// for `timeout`. A new socket has `auth` to send its first frame.
#[derive(Clone, Copy, Debug)]
#[expect(dead_code, reason = "the WebSocket route reads it")]
pub(crate) struct Keepalive {
    pub(crate) interval: Duration,
    pub(crate) timeout: Duration,
    pub(crate) auth: Duration,
}

impl Default for Keepalive {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(30),
            timeout: Duration::from_secs(90),
            auth: Duration::from_secs(8),
        }
    }
}

/// How many recovery keys are hashed or checked at once.
const KEY_HASHING_PERMITS: usize = 2;

/// The state of a server started from the environment: uploads go to
/// GHOSTCHAT_ATTACHMENT_DIR or `muhabbet-uploads` in the working directory,
/// and GHOSTCHAT_INVITE_CODE is honoured.
pub async fn build_state(db: SqlitePool) -> AppState {
    let attachment_dir = env::var_os("GHOSTCHAT_ATTACHMENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("muhabbet-uploads"));
    let mut state = build_state_with_attachment_dir(db, attachment_dir).await;
    state.invite_code = invite_code_from_env();
    state
}

/// The state with uploads in `attachment_dir` and open sign-up (the
/// desktop's built-in server never asks for an invite code).
pub async fn build_state_with_attachment_dir(db: SqlitePool, attachment_dir: PathBuf) -> AppState {
    AppState {
        db,
        attachment_dir,
        invite_code: None,
        limiter: Arc::new(Mutex::new(HashMap::new())),
        key_hashing: Arc::new(tokio::sync::Semaphore::new(KEY_HASHING_PERMITS)),
        distributed_limiter: ratelimit::RateLimiter::from_env(),
        require_redis: env::var("GHOSTCHAT_REQUIRE_REDIS").as_deref() == Ok("1"),
        keepalive: Keepalive::default(),
    }
}

/// GHOSTCHAT_INVITE_CODE, trimmed; unset or blank means open sign-up.
pub(crate) fn invite_code_from_env() -> Option<String> {
    env::var_os("GHOSTCHAT_INVITE_CODE")
        .map(|code| code.to_string_lossy().trim().to_owned())
        .filter(|code| !code.is_empty())
}
