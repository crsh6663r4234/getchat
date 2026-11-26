//! Accounts without passwords (docs/PROTOCOL.md): sign-up with only a name,
//! the recovery key that opens the account on another computer, and the
//! sessions a client keeps.

use super::*;
use crate::{
    model::user_json,
    text::{clean, is_color, name_key},
};
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{body::Bytes, extract::ConnectInfo};
use rand::{rngs::OsRng, Rng, RngCore};
use serde_json::{json, Value};
use tokio::sync::OwnedSemaphorePermit;

/// A user as stored, without the hash of the recovery key.
#[derive(Clone, Debug, sqlx::FromRow)]
pub(crate) struct UserRow {
    pub(crate) id: i64,
    pub(crate) name: String,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the handlers that compare names read it")
    )]
    pub(crate) name_key: String,
    pub(crate) color: String,
    pub(crate) avatar: Option<String>,
    pub(crate) about: String,
    pub(crate) custom_status: String,
    pub(crate) status_pref: String,
    pub(crate) created_at: i64,
}

/// The columns of a `UserRow`, in a query on `users`.
const USER_COLUMNS: &str = "users.id, users.name, users.name_key, users.color, users.avatar, \
     users.about, users.custom_status, users.status_pref, users.created_at";

/// The colors sign-up picks from when it is given none.
const PALETTE: [&str; 8] = [
    "#e8590c", "#2f9e44", "#1971c2", "#c2255c", "#7048e8", "#0c8599", "#e67700", "#5c940d",
];

/// The longest name, in characters.
const MAX_NAME: usize = 24;
const SIGN_UPS_PER_CLIENT: usize = 10;
const SIGN_UP_WINDOW: Duration = Duration::from_secs(60 * 60);
const KEY_FAILURES_PER_CLIENT: usize = 10;
const KEY_FAILURE_WINDOW: Duration = Duration::from_secs(10 * 60);

/// The token of `Authorization: Bearer <token>`.
pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|token| !token.is_empty())
}

/// The user of session `token`, None for an unknown token. A database
/// failure is logged and reads as None too.
#[cfg_attr(not(test), expect(dead_code, reason = "the WebSocket route uses it"))]
pub(crate) async fn user_by_token(db: &SqlitePool, token: &str) -> Option<UserRow> {
    session_user(db, token).await.unwrap_or_else(|error| {
        tracing::error!(%error, "could not look up a session");
        None
    })
}

/// The caller of an authenticated request: 401 `Oturum geçersiz.` for a
/// missing or unknown token. A database failure is a 500, not a 401, because
/// a client gives up its session only on a 401.
pub(crate) async fn require_user(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<UserRow, ApiError> {
    let token = bearer(headers).ok_or_else(ApiError::unauthorized)?;
    session_user(&state.db, token)
        .await
        .map_err(database_error)?
        .ok_or_else(ApiError::unauthorized)
}

/// `POST /api/register {name, invite?, color?}` → `{token, recoveryKey, user}`.
pub(crate) async fn register(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    // Every attempt counts, so the invite code cannot be guessed faster.
    let sign_ups = format!("sign-up:{}", client_limit_key(client_ip(peer, &headers)));
    if !allow_rate(&state, &sign_ups, SIGN_UPS_PER_CLIENT, SIGN_UP_WINDOW) {
        return Err(too_many_attempts());
    }
    let body = json_body(&body);
    if let Some(code) = &state.invite_code {
        // Trimmed like the code read from GHOSTCHAT_INVITE_CODE.
        if text_field(&body, "invite").map(str::trim) != Some(code.as_str()) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "Davet kodu yanlış."));
        }
    }
    let name = clean(text_field(&body, "name").unwrap_or_default(), MAX_NAME);
    if name.chars().count() < 2 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "Ad en az 2 harf olmalı.",
        ));
    }
    if name.chars().any(|c| c.is_whitespace() || c == '@') {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "Adda boşluk veya @ olamaz.",
        ));
    }
    let color = match text_field(&body, "color") {
        Some(color) if is_color(color) => color.to_owned(),
        _ => PALETTE[OsRng.gen_range(0..PALETTE.len())].to_owned(),
    };
    let account = create_account(&state, &name, &color).await?;
    Ok(Json(json!({
        "token": account.token,
        "recoveryKey": account.recovery_key,
        "user": self_view(&account.user),
    })))
}

/// `POST /api/recover {key}` → `{token, user}`: a new session for the owner
/// of a recovery key. After ten failures within ten minutes a client gets
/// 429 until the oldest of them is ten minutes old, even with the right key.
/// Each attempt takes its place in that limit before the key is checked,
/// and one that succeeds gives it back.
pub(crate) async fn recover(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let failures = format!(
        "key-failure:{}",
        client_limit_key(client_ip(peer, &headers))
    );
    if !allow_rate(
        &state,
        &failures,
        KEY_FAILURES_PER_CLIENT,
        KEY_FAILURE_WINDOW,
    ) {
        return Err(too_many_attempts());
    }
    let body = json_body(&body);
    // A pasted key may come with whitespace around it.
    let key = text_field(&body, "key").unwrap_or_default().trim();
    let Some(user) = user_for_key(&state, key).await? else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Anahtar geçersiz."));
    };
    refund_rate(&state, &failures);
    let token = insert_session(&state.db, user.id)
        .await
        .map_err(database_error)?;
    Ok(Json(json!({"token": token, "user": self_view(&user)})))
}

/// `POST /api/logout` → `{ok: true}`: ends the calling session only.
pub(crate) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let token = bearer(&headers).ok_or_else(ApiError::unauthorized)?;
    let ended = sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(session_hash(token))
        .execute(&state.db)
        .await
        .map_err(database_error)?;
    if ended.rows_affected() == 0 {
        return Err(ApiError::unauthorized());
    }
    Ok(Json(json!({"ok": true})))
}

/// `GET /api/me` → `{user}`, as the caller sees themself.
pub(crate) async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let user = require_user(&state, &headers).await?;
    Ok(Json(json!({"user": self_view(&user)})))
}

/// `POST /api/me/recovery-key` → `{recoveryKey}`: a new key replaces the
/// old one, which stops working; the sessions stay.
pub(crate) async fn rotate_recovery_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let user = require_user(&state, &headers).await?;
    let recovery_key = new_recovery_key(user.id);
    let permit = hashing_permit(&state).await?;
    sqlx::query("UPDATE users SET recovery_hash = ? WHERE id = ?")
        .bind(hash_key(permit, recovery_key.clone()).await?)
        .bind(user.id)
        .execute(&state.db)
        .await
        .map_err(database_error)?;
    Ok(Json(json!({ "recoveryKey": recovery_key })))
}

/// What sign-up made: the user, its recovery key and its first session.
struct NewAccount {
    user: UserRow,
    recovery_key: String,
    token: String,
}

/// Creates a user named `name`, or the first free `numbered_name` of it
/// when another user has the same name key, with its recovery key and first
/// session. The key contains the user id, so the row, the key's hash and
/// the session are written in one transaction. The hashing permit is taken
/// before the transaction starts, so a sign-up waiting for one holds no
/// database connection or lock.
async fn create_account(state: &AppState, name: &str, color: &str) -> Result<NewAccount, ApiError> {
    let permit = hashing_permit(state).await?;
    let mut transaction = state.db.begin().await.map_err(database_error)?;
    let mut number = 1;
    let id = loop {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            numbered_name(name, number)
        };
        // The unique name key decides: a taken one fails the insert, also
        // when a sign-up running at the same time took it a moment ago.
        let inserted = sqlx::query(
            "INSERT INTO users (name, name_key, recovery_hash, color, created_at) \
             VALUES (?, ?, '', ?, ?)",
        )
        .bind(&candidate)
        .bind(name_key(&candidate))
        .bind(color)
        .bind(now_ms())
        .execute(&mut *transaction)
        .await;
        match inserted {
            Ok(done) => break done.last_insert_rowid(),
            Err(sqlx::Error::Database(error)) if error.is_unique_violation() => number += 1,
            Err(error) => return Err(database_error(error)),
        }
    };
    let recovery_key = new_recovery_key(id);
    sqlx::query("UPDATE users SET recovery_hash = ? WHERE id = ?")
        .bind(hash_key(permit, recovery_key.clone()).await?)
        .bind(id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    let token = insert_session(&mut *transaction, id)
        .await
        .map_err(database_error)?;
    let user = user_by_id(&mut *transaction, id)
        .await
        .map_err(database_error)?
        .ok_or_else(ApiError::internal)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(NewAccount {
        user,
        recovery_key,
        token,
    })
}

/// `base` with `number` after it, `base` cut so that the result keeps to
/// the 24 characters of a name.
pub(crate) fn numbered_name(base: &str, number: u64) -> String {
    let number = number.to_string();
    base.chars()
        .take(MAX_NAME.saturating_sub(number.len()))
        .chain(number.chars())
        .collect()
}

/// A new recovery key of user `id`: `MUH1-<id>-<secret>`, the secret being
/// 16 random bytes in lowercase base32 without padding (26 characters).
fn new_recovery_key(id: i64) -> String {
    let mut secret = [0u8; 16];
    OsRng.fill_bytes(&mut secret);
    format!("MUH1-{id}-{}", base32_lower(&secret))
}

/// The user id in a key of the form `MUH1-<id>-<26 lowercase base32
/// characters>`, the id written as keys are made; None for anything else.
fn key_user_id(key: &str) -> Option<i64> {
    let (id, secret) = key.strip_prefix("MUH1-")?.split_once('-')?;
    let secret_ok = secret.len() == 26
        && secret
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'2'..=b'7'));
    let id = id
        .parse::<i64>()
        .ok()
        .filter(|parsed| *parsed > 0 && parsed.to_string() == id)?;
    secret_ok.then_some(id)
}

/// The user whose current recovery key is `key`: looked up by the id in the
/// key, then checked against the stored hash.
async fn user_for_key(state: &AppState, key: &str) -> Result<Option<UserRow>, ApiError> {
    let Some(id) = key_user_id(key) else {
        return Ok(None);
    };
    let stored: Option<String> = sqlx::query_scalar("SELECT recovery_hash FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(database_error)?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    let permit = hashing_permit(state).await?;
    if !key_matches(permit, key.to_owned(), stored).await {
        return Ok(None);
    }
    user_by_id(&state.db, id).await.map_err(database_error)
}

/// What is stored of a recovery key: its Argon2id hash with the default
/// parameters and a random salt. Hashing is slow on purpose, so it runs on
/// the blocking pool, off the threads that serve requests, holding `permit`
/// until it is done (also when the request is dropped meanwhile).
async fn hash_key(permit: OwnedSemaphorePermit, key: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Argon2::default()
            .hash_password(key.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|hash| hash.to_string())
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(ApiError::internal)
}

/// Whether `stored` is the hash of `key`, checked on the blocking pool while
/// holding `permit`.
async fn key_matches(permit: OwnedSemaphorePermit, key: String, stored: String) -> bool {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        PasswordHash::new(&stored).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(key.as_bytes(), &hash)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false)
}

/// One of the few permits to hash or check a recovery key, waited for.
async fn hashing_permit(state: &AppState) -> Result<OwnedSemaphorePermit, ApiError> {
    Arc::clone(&state.key_hashing)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal())
}

/// Starts a session of user `user_id` and returns its token, 32 random bytes
/// as hex. Only the token's SHA-256 is stored.
async fn insert_session<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    user_id: i64,
) -> Result<String, sqlx::Error> {
    let token = random_hex(32);
    sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at) VALUES (?, ?, ?)")
        .bind(session_hash(&token))
        .bind(user_id)
        .bind(now_ms())
        .execute(db)
        .await?;
    Ok(token)
}

async fn user_by_id<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    id: i64,
) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {USER_COLUMNS} FROM users WHERE users.id = ?"
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

async fn session_user(db: &SqlitePool, token: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {USER_COLUMNS} FROM sessions JOIN users ON users.id = sessions.user_id \
         WHERE sessions.token_hash = ?"
    ))
    .bind(session_hash(token))
    .fetch_optional(db)
    .await
}

/// The user as they see themself: the chosen status and the custom status.
fn self_view(user: &UserRow) -> Value {
    user_json(user, &user.status_pref, &user.custom_status)
}

/// The request body as JSON. A body that is not JSON has no fields, so it
/// gets the same answer as one without the field asked for.
fn json_body(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or_default()
}

/// The text field `name` of `body`; None when it is missing or not text.
fn text_field<'a>(body: &'a Value, name: &str) -> Option<&'a str> {
    body.get(name)?.as_str()
}

fn too_many_attempts() -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "Çok fazla deneme. Biraz sonra tekrar dene.",
    )
}

/// A failed query: logged, and answered 500.
fn database_error(error: sqlx::Error) -> ApiError {
    tracing::error!(%error, "database error");
    ApiError::internal()
}
