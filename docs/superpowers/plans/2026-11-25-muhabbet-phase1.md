# Muhabbet phase 1: new server and client Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace GhostChat's server API with the Muhabbet protocol (in Rust) and its desktop UI with the Muhabbet client. Everything except calls is in scope. The update, self-update and backup machinery stays intact.

**Architecture:** `crates/server` keeps its operations core and gets new modules for accounts, uploads, a WebSocket hub and the protocol handlers. The core is `startup.rs`, `self_update.rs`, `database.rs`, `ratelimit.rs`, `admission.rs`, `api_error.rs` and `/health`. The desktop shell loses the MLS crypto code. It keeps the updater, credentials, notifications and the embedded server. The Muhabbet client files replace `crates/desktop/ui`, plus small pure helper modules that Node tests cover.

**Tech Stack:** Rust (Axum 0.7, sqlx/SQLite, argon2, sha2, rand, tower-http), Tauri 2, vanilla ES modules, Node test scripts.

**Spec:** `docs/superpowers/specs/2026-11-25-muhabbet-replacement-design.md`.

**Protocol (binding for every task):** `docs/PROTOCOL.md`. Every route, event, field, limit and Turkish text comes from there verbatim.

**Client source:** `C:\Users\Casper\Desktop\ofis\muhabbet\app\src\`: `index.html`, `styles.css`, `ui.js`, `sounds.js`, `emoji.js`, `markdown.js`, `main.js` (not `call.js`). It speaks the Node prototype's protocol, which `docs/PROTOCOL.md` is derived from. Task 9 lists the differences.

**Old code for reference:** `git show main:<path>`, for example `main:crates/server/src/tests.rs` or `main:crates/desktop/ui/main.js`.

## Global Constraints

- **No calls in phase 1.**
  - The server ignores `call*` messages.
  - Every `Convo.call` is `null` and `iceServers` is `[]`.
  - The self-update `CallsActive` hook is `Arc::new(|| false)`.
  - The client renders no call button, ring, call stage or voice bar.
- **Crate API stays.** These items are used by `crates/server/src/main.rs`, `crates/desktop/src/main.rs` and `crates/server/tests/`:
  - `build_state`, `build_state_with_attachment_dir`
  - `serve`, `bind_default`, `run_standalone`
  - `open_database`, `is_pre_upgrade_backup_error`, `PreUpgradeBackupError`
  - `self_update::*`, `ratelimit`, `SERVER_VERSION`
  - New: `resolve_database_path`.
  - `/health` keeps its handler and answer.
- **Environment variables.**
  - Still read: `GHOSTCHAT_BIND`, `GHOSTCHAT_DATABASE`, `GHOSTCHAT_ATTACHMENT_DIR`, `GHOSTCHAT_AUTO_UPDATE`, `GHOSTCHAT_UPDATE_CHANNEL`, `GHOSTCHAT_EXPECT_VERSION`, `GHOSTCHAT_REDIS_URL`, `GHOSTCHAT_REDIS_CLUSTER_URLS`, `GHOSTCHAT_REDIS_NAMESPACE`, `GHOSTCHAT_REDIS_TIMEOUT_MS`, `GHOSTCHAT_REQUIRE_REDIS`.
  - New: `GHOSTCHAT_INVITE_CODE`.
  - Documented for phase 2 but unused now: `GHOSTCHAT_STUN_URLS`, `GHOSTCHAT_TURN_URLS`, `GHOSTCHAT_TURN_SHARED_SECRET`.
  - Gone: `GHOSTCHAT_LIVEKIT_*`.
- **Migrations.** A new migration set starts at `0001`; `FIRST_ONE_WAY_MIGRATION` is `2`.
- **GhostChat's data is the way back and is never written.** This covers:
  - a GhostChat database (any file with a `conversations` table);
  - the `ghostchat-attachments` folder;
  - the `GhostChat.*` entries in Windows Credential Manager.
- **Upload folder.** Uploads default to `muhabbet-uploads`:
  - next to the database for the standalone server;
  - `<app data>/muhabbet-uploads` for the desktop;
  - the working directory for `build_state`.
  - An explicit `GHOSTCHAT_ATTACHMENT_DIR` is used as given. GhostChat's files there are named `<uuid>.blob` and never match an upload name.
- **Client settings kept from GhostChat**, under the same `localStorage` keys: `ghostchat.server` (server choice) and `ghostchat.update.beta` (beta channel).
- **Dependencies.**
  - No new runtime dependency except those a task names.
  - `tokio-tungstenite` may be added as a server dev-dependency.
  - `Cargo.lock` changes are committed, and every command uses `--locked`.
- **UI.** Text is Turkish only. The desktop CSP changes only as Task 9 says; there are never inline scripts or inline event attributes.
- **Checks green before every commit:**
  - `cargo fmt --all -- --check`
  - `cargo test --locked -p ghostchat-server`
  - `for f in scripts/test-*.cjs; do node "$f"; done`
  - `for f in crates/desktop/ui/*.js; do node --check "$f"; done`
  - `git diff --check`
  - Known environment-only failures on this Windows checkout: `test-release-workflows.cjs` (CRLF) and `test-audio-browser.cjs` (no playwright) until Task 9 deletes it. They must fail exactly as on the base commit, and nothing else may fail.
  - Tasks 8–10 also run `cargo check --locked -p ghostchat-desktop`. Task 8 runs `cargo test --locked -p ghostchat-desktop`.

## Review Focus

- **The 6.0.0 app meets a server still on 5.x.**
  - Servers update themselves on their own schedule, hours apart from the apps, so on such a server `GET /api/info` answers 404.
  - The app must say "Sunucu henüz Muhabbet'e geçmedi. Güncellenince kendiliğinden bağlanacağım." and retry every 30 s. It must not show a sign-up form that fails.
  - Test in Task 9 (`startSession` → `oldServer`).
- **Everyone signs up again on update day, through a reverse proxy or Cloudflare tunnel.**
  - Every TCP peer is then 127.0.0.1, so limits keyed on the peer would refuse the 11th sign-up of the hour for everybody.
  - Tests in Task 2 (`client_ip_rules`, `register_limit_is_per_forwarded_ip`).
- **A 5.x standalone server whose `GHOSTCHAT_DATABASE` names a GhostChat database.**
  - It must start on `muhabbet.sqlite` in the same folder and leave the old file byte-identical. Otherwise its self-update health check fails forever.
  - Test in Task 1.
- **What people chose in GhostChat survives the update.**
  - Their server (`ghostchat.server`, including "this computer" and the legacy address).
  - Their beta channel.
  - Start at login. The Run entry still names the old exe path.
  - GhostChat's saved credentials are neither read nor deleted.
  - Tests in Task 9 (`chooseServer`), Task 10 (`updateChannel`) and Task 8 (`credential_target`, `run_entry_repair`).
- **Turkish dotted and dotless i.**
  - `İrem`, `irem` and `IREM` are one name: sign-up gives `irem2`, a friend request for `IREM` finds `İrem`, and `@irem` is a mention of `İrem`.
  - Tests in Tasks 1, 2, 5 and 6.

---

### Task 1: Server teardown, new schema, database guard

**Files:**
- **Delete** from `crates/server/src/`: `account_data.rs`, `attachments.rs`, `auth.rs`, `conversations.rs`, `crypto_devices.rs`, `crypto_events.rs`, `crypto_lock.rs`, `device_proof.rs`, `group_invites.rs`, `group_membership.rs`, `media_relay.rs`, `media_revocation.rs`, `messages.rs`, `planner.rs`, `social.rs`, `users.rs`, `voice.rs`, `websocket.rs`, `tests.rs`.
  - Also delete every file in `crates/server/migrations/`.
  - Phase 2 brings `media_relay.rs` back from `main`.
- **Create:** `crates/server/migrations/0001_muhabbet.sql`, `crates/server/src/text.rs`, `crates/server/src/secrets.rs`, `crates/server/src/tests/mod.rs`, `crates/server/src/tests/basics.rs`, `crates/server/src/tests/database.rs`. In this plan, `tests/<name>.rs` always means `crates/server/src/tests/<name>.rs`, the crate's unit-test modules; `crates/server/tests/` holds only `sqlite_version.rs`.
- **Modify:**
  - `lib.rs`: modules and the router. `/health` is unchanged. Add `GET /api/info`, a fallback 404 and CORS per PROTOCOL. Keep the `distributed_admission` layer.
  - `app_state.rs`, `api_error.rs`.
  - `admission.rs`: `session_hash` now comes from `secrets`.
  - `database.rs`.
  - `startup.rs`: remove `BackgroundTasks`, since nothing is left for it to run. `CallsActive` becomes `Arc::new(|| false)`.
  - `main.rs`.
  - `crates/server/Cargo.toml` and `Cargo.lock`: drop `hmac`, `sha1`, `ed25519-dalek` and any other dependency nothing uses any more, counting `crates/server/tests/` as a user.

**Interfaces:**
- Produces:
  - **Schema `0001_muhabbet.sql`.** All timestamps are INTEGER ms. `AUTOINCREMENT` makes sure no id is ever reused; a reused id would make read positions and replies point at the wrong message.
    - `users(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, name_key TEXT NOT NULL UNIQUE, recovery_hash TEXT NOT NULL, color TEXT NOT NULL, avatar TEXT, about TEXT NOT NULL DEFAULT '', custom_status TEXT NOT NULL DEFAULT '', status_pref TEXT NOT NULL DEFAULT 'online', created_at INTEGER NOT NULL)`
    - `sessions(token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, created_at INTEGER NOT NULL)`
    - `friendships(a, b → users ON DELETE CASCADE, status TEXT CHECK IN ('pending','accepted'), requester INTEGER NOT NULL, created_at, PRIMARY KEY (a, b), CHECK (a < b))`
    - `convos(id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT CHECK IN ('dm','group'), name TEXT, icon TEXT, owner_id INTEGER, dm_key TEXT UNIQUE, last_activity INTEGER NOT NULL, created_at INTEGER NOT NULL)`
    - `convo_members(convo_id → convos ON DELETE CASCADE, user_id → users ON DELETE CASCADE, joined_seq INTEGER NOT NULL, last_read_id INTEGER NOT NULL DEFAULT 0, hidden INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (convo_id, user_id))`
    - `messages(id INTEGER PRIMARY KEY AUTOINCREMENT, convo_id → convos ON DELETE CASCADE, user_id INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT 'text', text TEXT NOT NULL DEFAULT '', attachments TEXT NOT NULL DEFAULT '[]', reply_to INTEGER, edited_at INTEGER, pinned INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL)`, with an index on `(convo_id, id)`
    - `reactions(message_id → messages ON DELETE CASCADE, user_id → users ON DELETE CASCADE, emoji TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (message_id, user_id, emoji))`. Reactions are ordered by `rowid`.
  - **`pub fn resolve_database_path(configured: &str) -> String`** in `database.rs`, re-exported.
    - It returns `configured` unless that file exists and has a table named `conversations`. Every GhostChat database has had that table since its first migration; Muhabbet's is `convos`.
    - For a GhostChat file it returns `muhabbet.sqlite` in the same folder and logs one `tracing::warn!` line in Turkish and one in English.
    - It inspects through a read-only connection, so the file's bytes never change. A file it cannot read counts as not GhostChat.
    - `main.rs` resolves the path before calling `run_standalone`, so the self-update backups also use the resolved path.
  - **`AppState`:** `{ db, attachment_dir: PathBuf, invite_code: Option<String>, limiter, distributed_limiter, require_redis, keepalive: Keepalive }`.
    - `limiter`, `distributed_limiter` and `require_redis` are kept as they are.
    - `Keepalive` gains `auth: Duration` (8 s), the first-frame wait of Task 4.
    - Task 4 adds `hub`.
    - `invite_code` is read from `GHOSTCHAT_INVITE_CODE` (trimmed, blank means none) only by `build_state` and `run_standalone`. `build_state_with_attachment_dir`, which the desktop uses, leaves it `None`, so the desktop's embedded server never asks for one (spec point 3).
  - **`api_error.rs`:** every text is Turkish per PROTOCOL. Constructors that nothing calls are removed.
    - `unauthorized` → `Oturum geçersiz.`
    - `not_found` → `Bulunamadı.`
    - `internal` → `Sunucu bu isteği tamamlayamadı.`
    - `too_large` → `Dosya çok büyük (en fazla 100 MB).`
    - admission 429 → `Çok fazla istek. Biraz sonra tekrar dene.`
    - admission 503s → `Sunucu şu an hizmet veremiyor.`
  - **`text.rs`:** `clean(s: &str, max: usize) -> String`, `name_key(s: &str) -> String`, `is_reaction_emoji(s: &str) -> bool`, `is_upload_url(s: &str) -> bool` (shape only).
  - **`secrets.rs`:**
    - `random_hex(bytes: usize) -> String` (OsRng)
    - `session_hash(token: &str) -> String` (SHA-256, lowercase hex)
    - `base32_lower(bytes: &[u8]) -> String` (RFC 4648 alphabet, lowercase, no padding)
  - **`lib.rs`:** `pub(crate) fn now_ms() -> i64`.
  - **Test harness `tests/mod.rs`:**
    - `TestServer::start().await` and `TestServer::start_with(|state: &mut AppState| …).await`.
    - Each server gets a temp-dir database through `open_database`, a temp upload folder through `build_state_with_attachment_dir`, and `serve` on `127.0.0.1:0`.
    - Methods: `base() -> String`, `client() -> reqwest::Client`, `state() -> &AppState`, `attachment_dir() -> &Path`.
- [ ] **Step 1: Write the failing tests.**
  - `tests/basics.rs`:
    - `health_reports_server_version`: `{status:"ok", service:"ghostchat", version: SERVER_VERSION}`.
    - `info_reports_name_version_invite_flag_and_no_ice_servers`: `{name:"Muhabbet", version, inviteRequired:false, iceServers:[]}`. With `invite_code` set, `inviteRequired:true`.
    - `cors_preflight_answers_204`: `OPTIONS /api/register` → 204 with the three PROTOCOL headers.
    - `unknown_route_is_404_in_turkish`: body `{"error":"Bulunamadı."}`.
    - `clean_strips_controls_and_cuts_by_characters`: `clean("a\u{0007}b ğğğ", 4) == "ab ğ"` and `clean("  x  ", 10) == "x"`.
    - `name_key_folds_case_and_turkish_i`: `name_key("İREM") == name_key("irem")`, `name_key("IŞIL") == name_key("ışıl")`, `name_key("Ayşe") == "ayşe"`.
    - `base32_matches_rfc4648`: `base32_lower(b"foobar") == "mzxw6ytboi"`.
    - `reaction_emoji_rules`: `👍`, `🇹🇷`, `❤️` and `©` are true; `a`, `1`, `👍 👍` and 17×`👍` are false.
    - `upload_url_shape`: `/uploads/` plus 32 lowercase hex, optionally `.png`, is true. Uppercase hex, 31 hex, `/uploads/../x` and `.toolongext` are false.
  - `tests/database.rs`:
    - `resolve_keeps_a_missing_or_muhabbet_path`.
    - `resolve_moves_off_a_ghostchat_database`: create a temp `ghostchat.sqlite` with a `conversations` table and take the SHA-256 of its bytes. Resolve returns the sibling `muhabbet.sqlite`, and the hash is the same afterwards.
    - Ported from `git show main:crates/server/src/tests.rs`, adapted only to the new migration numbers:
      - `standalone_server_releases_its_port_for_a_self_update_and_listens_again`
      - `self_update_backup_replaces_the_previous_one_with_current_data`
      - `a_fresh_database_gets_no_upgrade_backup`
      - `an_existing_upgrade_backup_is_not_overwritten`
      - `upgrade_backups_are_rotated_to_the_three_newest_after_a_new_one`
      - `an_upgrade_backup_that_cannot_be_written_stops_the_migration`
      - `upgrading_past_0025_writes_one_backup_of_the_old_database`, renamed `a_one_way_migration_writes_one_backup_of_the_old_database`
    - The backup tests drive `backup_before_upgrade` with a runtime `sqlx::migrate::Migrator::new` over a temp folder holding `0001_a.sql` and `0002_b.sql`.
  - The tests inside `self_update.rs` and `crates/server/tests/sqlite_version.rs` stay unchanged.
- [ ] **Step 2: Run the tests to see them fail.** Run `cargo test --locked -p ghostchat-server`. Expected: the new tests fail on missing functions.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run all checks.** All checks are green, and `cargo check --locked -p ghostchat-desktop` passes. The desktop still builds because it only uses the kept crate API.
- [ ] **Step 5: Commit** `feat(server): Muhabbet schema and database guard, old API removed`.

### Task 2: Accounts, sessions and client IP

**Files:**
- Create: `crates/server/src/accounts.rs`, `crates/server/src/model.rs`, `crates/server/src/tests/accounts.rs`.
- Modify: `lib.rs` (routes), `admission.rs`, `startup.rs`.
  - `startup.rs`: both `serve` and `serve_standalone` serve `router(state).into_make_service_with_connect_info::<SocketAddr>()`.

**Interfaces:**
- Consumes: Task 1's schema, `text::{clean, name_key}`, `secrets::*`, `allow_rate`.
- Produces:
  - **Routes** exactly as in PROTOCOL: `POST /api/register`, `POST /api/recover`, `POST /api/logout`, `GET /api/me`, `POST /api/me/recovery-key`. That includes the key format, hashing (Argon2id with default parameters), name uniquifying, colors, limits and texts.
  - **Recovery key creation.** The key contains the user id, so the user row and its key hash are written in one transaction.
  - **`admission::client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr`**, the PROTOCOL rule.
    - "Loopback or private" means: IPv4 loopback, private and link-local; IPv6 loopback, `fc00::/7` and `fe80::/10`; and IPv4-mapped forms of these.
  - **`admission::rate_exhausted(state, key, count, period) -> bool`.** Same window as `allow_rate`, but it records nothing. Used for "10 failures, then 429".
  - **`accounts::UserRow`:** `{ id: i64, name, name_key, color, avatar: Option<String>, about, custom_status, status_pref, created_at: i64 }`.
  - **Account helpers:**
    - `accounts::user_by_token(db: &SqlitePool, token: &str) -> Option<UserRow>`
    - `accounts::bearer(headers: &HeaderMap) -> Option<&str>`
    - `accounts::require_user(state: &AppState, headers: &HeaderMap) -> Result<UserRow, ApiError>`, which gives 401 `Oturum geçersiz.`
  - **`model::user_json(row: &UserRow, status: &str, custom_status: &str) -> Value`.** This is the PROTOCOL User object. The self view passes `row.status_pref` and `row.custom_status`. Task 4 builds the view for others on top of it.
- [ ] **Step 1: Write the failing tests** (the test client's peer is 127.0.0.1, so `X-Forwarded-For` picks the IP):
  - `register_returns_token_key_and_user`:
    - the token is 64 hex;
    - the key matches `^MUH1-<id>-[a-z2-7]{26}$`;
    - the user is `{id, name, color: #rrggbb, avatar:null, about:"", customStatus:"", status:"online", createdAt}`.
  - `register_uniquifies_by_name_key`:
    - `Ayşe`, then `ayşe` → `ayşe2`, then `AYŞE` → `AYŞE3`;
    - `İrem`, then `irem` → `irem2`;
    - when 24-character `abcdefghijklmnopqrstuvwx` is taken, the next one becomes `abcdefghijklmnopqrstuvw2`.
  - `register_rejects_bad_names`:
    - `"a"` → 400 `Ad en az 2 harf olmalı.`;
    - `"iki kelime"` and `"x@y"` → 400 `Adda boşluk veya @ olamaz.`
  - `register_cuts_long_names_to_24`.
  - `register_uses_given_color_or_a_palette_color`.
  - `invite_code_enforced_when_set`: 403 `Davet kodu yanlış.`; the right code gives 200.
  - `recover_with_key_gives_a_new_session`.
  - `recover_rejects_wrong_or_malformed_key` → 401 `Anahtar geçersiz.`
  - `recover_limited_after_10_failures_per_ip`: the 11th attempt gets 429 even with the right key. Another `X-Forwarded-For` still works.
  - `register_limit_is_per_forwarded_ip`: 10 sign-ups from `203.0.113.1` succeed and the 11th gets 429 `Çok fazla deneme. Biraz sonra tekrar dene.`. One from `203.0.113.2` gets 200.
  - `client_ip_rules`:
    - a public peer with `X-Forwarded-For` → the peer;
    - loopback with `X-Forwarded-For: 198.51.100.1, 198.51.100.2` → `198.51.100.2`;
    - loopback with only `CF-Connecting-IP` → that address;
    - loopback with unparsable headers → the peer;
    - peer `10.0.0.5` with `X-Forwarded-For` → its last entry.
  - `me_returns_the_self_view`.
  - `me_without_token_is_401_in_turkish`.
  - `logout_invalidates_only_that_session`.
  - `rotating_the_key_invalidates_the_old_key_and_keeps_sessions`.
  - `tokens_and_keys_are_not_stored_in_clear`: no database row contains the token or the key.
- [ ] **Steps 2–5:** fail → implement → green → commit `feat(server): password-free accounts with recovery keys`.

### Task 3: Uploads

**Files:**
- Create: `crates/server/src/uploads.rs`, `crates/server/src/tests/uploads.rs`.
- Modify: `lib.rs` and the workspace `Cargo.toml`, which adds the `fs` feature to `tower-http`.

**Interfaces:**
- Consumes: `accounts::require_user`, `secrets::random_hex`, `text::{clean, is_upload_url}`.
- Produces:
  - **`POST /api/upload`** and **`GET /uploads/*`** per PROTOCOL: the stored name rule, the content type list, the headers and `Range`.
  - `pub(crate) const MAX_UPLOAD: u64 = 100 * 1024 * 1024`.
  - The upload route disables Axum's default body limit and streams into `<random>.part`, which is renamed when complete and deleted on any failure.
  - `GET` is served with `tower_http::services::ServeFile` plus the PROTOCOL headers.
  - **`pub(crate) fn upload_exists(state: &AppState, url: &str) -> bool`**: `is_upload_url` plus the file exists.
- [ ] **Step 1: Write the failing tests:**
  - `upload_roundtrip_png_is_inline`: type `image/png`, nosniff, the immutable cache header and CSP, no `Content-Disposition`.
  - `upload_pdf_is_an_attachment`.
  - `upload_keeps_a_safe_extension_only`:
    - `X-File-Name` `..%2F..%2Fx.EXE` is stored as `….exe`, and the answer's `name` is `x.EXE`: the part after the last `/` or `\`, then `clean(…, 120)`;
    - `a.tar.gz` → `.gz`;
    - `noext` → no extension.
  - `upload_decodes_the_file_name`: `%C3%A7i%C3%A7ek.png` → `çiçek.png`.
  - `upload_requires_a_session` → 401.
  - `upload_empty_is_400`.
  - `upload_over_the_limit_is_413_and_leaves_no_file`: stream `MAX_UPLOAD + 1` generated bytes. The answer is 413, and the upload folder is empty afterwards.
  - `uploads_support_range_requests`: `Range: bytes=0-3` → 206 with 4 bytes.
  - `uploads_reject_traversal_and_unknown_names`: `/uploads/..%2fx`, an unknown name and uppercase hex all give 404.
- [ ] **Steps 2–5** → commit `feat(server): uploads`.

### Task 4: WebSocket hub, init, presence and profile

**Files:**
- Create: `crates/server/src/hub.rs`, `ws.rs`, `profile.rs`, `crates/server/src/tests/ws.rs`.
- Modify: `lib.rs`, `app_state.rs` (`hub: hub::Hub`), `model.rs`.
- Test helpers in `tests/mod.rs`:
  - `TestServer::register(name) -> (String /*token*/, i64 /*id*/)`. Each call sends its own `X-Forwarded-For` address, so tests that need more than ten users never meet the sign-up limit.
  - `TestServer::insert_friendship(a, b, status)` (raw SQL)
  - `TestServer::ws(token) -> TestSocket`, which connects to `/ws` and sends the auth frame
  - `TestServer::ws_raw() -> TestSocket`
  - `TestSocket` methods:
    - `send(Value)`
    - `next_event(kind) -> Value`: waits up to 2 s for a frame of that `type`, skipping others
    - `no_event(kind, ms)`
    - `close_code() -> Option<u16>`

**Interfaces:**
- Consumes: `accounts::{user_by_token, UserRow}`, `model::user_json`, `uploads::upload_exists`.
- Produces:
  - **`hub::Hub`** (Clone, in-memory):
    - `register(user_id) -> (ConnId, mpsc::UnboundedReceiver<String>)`
    - `unregister(user_id, ConnId) -> bool`, true when that was the user's last connection
    - `send_user(user_id, &Value)`
    - `send_user_except(user_id, ConnId, &Value)`
    - `is_online(user_id) -> bool`
    - `set_idle(user_id, ConnId, bool)`
    - `is_idle(user_id) -> bool`, true when every live connection of the user is idle
  - **`model.rs`:**
    - `public_user(state, &UserRow, viewer_id) -> Value`: the PROTOCOL status and custom-status visibility.
    - `related_user_ids(db, user_id) -> Vec<i64>`: includes the user.
    - `public_convo(state, convo_id, viewer_id) -> Option<Value>`.
    - `convo_users(state, convo_id, viewer_id) -> Vec<Value>`.
    - `broadcast_user(state, user_id)`: sends `userUpdated` to the user and to every online related user, each with their own view. It runs whenever what others see changes, including the first connect, the last close and the user's overall idle flag.
  - **`ws.rs`:**
    - Route `GET /ws`, frames at most 256 KB (`max_message_size`).
    - The first frame must be `{"type":"auth","token"}` within `keepalive.auth`. A missing or malformed frame closes with 1008; an unknown token closes with 4001.
    - Then the server sends `init` per PROTOCOL and ticks keepalive (`keepalive.interval` ping, close after `keepalive.timeout` of silence).
    - The dispatch loop routes by `type` to `profile::handle`. Later tasks add `friends::handle`, `convos::handle` and `messages::handle`.
    - Every handler is `pub(crate) async fn handle(state: &AppState, conn: &Conn, kind: &str, msg: &Value) -> bool`, returning true when handled.
    - `pub(crate) struct Conn { id: ConnId, user_id: i64, sent: Mutex<VecDeque<Instant>> }`.
    - On close: unregister, then broadcast if what others see changed.
  - **`profile.rs`:** `setStatus`, `idle` and `updateProfile` per PROTOCOL.
- [ ] **Step 1: Write the failing tests:**
  - `ws_without_auth_frame_closes_1008`: `auth` shortened via `start_with`.
  - `ws_with_unknown_token_closes_4001`.
  - `init_contains_only_related_users`: A and B are friends via `insert_friendship`, C is unrelated. A's init has A and B but not C.
  - `presence_with_two_connections`:
    - B sees A online once A connects;
    - A opens a second connection and closes the first, and B gets no offline;
    - when A closes the last one, B sees `offline`.
  - `invisible_looks_offline_and_hides_custom_status`:
    - A sets `invisible` and a custom status;
    - B sees `offline` and `customStatus:""`;
    - A's own view shows `invisible` and the text.
  - `idle_needs_every_connection_idle`:
    - one of A's two connections sends `idle:true`, and B still sees `online`;
    - the second does too, and B sees `idle`;
    - one sends `idle:false`, and B sees `online`.
  - `idle_shows_only_for_the_online_preference`: with `dnd`, A stays `dnd`.
  - `update_profile_validates_color_avatar_about`:
    - a bad color and an avatar that is not an existing upload leave things unchanged;
    - `null` clears the avatar;
    - `about` is cut to 190.
  - `unrelated_users_get_no_user_events`: C gets no `userUpdated` about A.
  - `silent_connection_is_closed`: a short `timeout`, and a client that never reads, so it never pongs.
  - `oversized_frame_closes_the_connection`.
- [ ] **Steps 2–5** → commit `feat(server): websocket hub, init and presence`.

### Task 5: Friends

**Files:**
- Create: `crates/server/src/friends.rs`, `crates/server/src/tests/friends.rs`.
- Modify: `ws.rs` (dispatch).

**Interfaces:**
- Consumes: Task 4.
- Produces:
  - `friends::handle` for `friendRequest`, `friendRespond` and `friendRemove`.
  - `pub(crate) async fn relation(db, me: i64, other: i64) -> Option<&'static str>`, returning `"friend"`, `"outgoing"` or `"incoming"`.
- [ ] **Step 1: Write the failing tests:**
  - `request_accept_flow`:
    - the exact texts of both `friendResult`s;
    - B's `friendUpdate` has `relation:"incoming"`, `from` and `user` with A's name;
    - after accept both sides see `friend`, and A gets `accepted`.
  - `request_finds_the_name_by_name_key`: `"AYŞE"` finds `Ayşe` and `"IREM"` finds `İrem`.
  - `request_errors`: unknown, self, already friends and already sent, each with the exact text.
  - `mutual_request_makes_friends`.
  - `decline_and_cancel_delete_the_row`: both sides get `relation:null`.
  - `remove_friend`.
  - `only_the_receiver_can_accept`.
- [ ] **Steps 2–5** → commit `feat(server): friends`.

### Task 6: Conversations

**Files:**
- Create: `crates/server/src/convos.rs`, `crates/server/src/messages.rs` (only `post_message` here), `crates/server/src/tests/convos.rs`.
- Modify: `ws.rs`, `model.rs`.

**Interfaces:**
- Consumes: Tasks 4–5.
- Produces:
  - `convos::ConvoRow { id, kind, name: Option<String>, icon: Option<String>, owner_id: Option<i64>, last_activity, created_at }`.
  - `pub(crate) async fn require_member(db, convo_id, user_id) -> Option<ConvoRow>`.
  - `convos::handle` for `openDm`, `closeConvo`, `createGroup`, `groupAdd`, `groupLeave`, `groupRemove` and `groupEdit`.
  - `model::public_message(db, message_id) -> Option<Value>`.
  - `messages::post_message(state, convo_id, user_id, kind: &str, text: &str, attachments: &Value, reply_to: Option<i64>) -> i64`, following PROTOCOL "Posting a message", including un-hiding and `convoUpdated` before `message`.
  - Every `convoUpdated` carries `users`.
- [ ] **Step 1: Write the failing tests:**
  - `open_dm_is_hidden_for_the_other_until_the_first_message`:
    - B's init lists the DM with `hidden:true`;
    - after A posts, B gets `convoUpdated` with `hidden:false` before the `message`.
  - `open_dm_reuses_the_existing_one`.
  - `open_dm_only_with_related_users`: an unrelated id creates nothing and sends nothing.
  - `create_group_takes_friends_only_and_at_most_9_others`: non-friend ids are dropped; 12 friends give 10 members.
  - `create_group_with_one_friend_opens_a_dm_unless_forced`.
  - `group_member_users_include_non_friends`: A creates a group with friends B and C, who are not friends with each other. B's `convoUpdated.users` contains C's object.
  - `group_add_starts_the_read_position_at_the_last_message`: the new member has `unread == 0`.
  - `leave_passes_ownership_to_the_earliest_joined`.
  - `last_member_leaving_deletes_the_group`.
  - `remove_is_owner_only`.
  - `edit_posts_renamed_and_follows_the_icon_rules`.
  - `close_convo_hides_it_for_the_sender_only`.
  - `unread_and_mentions_counts`: `@ayşe` counts for `Ayşe`, `@irem` for `İrem` and `@Ayşe, bak` for `Ayşe`; `@ayşe2` and `mail@ayşe.com` do not count for `Ayşe`; own messages never count.
- [ ] **Steps 2–5** → commit `feat(server): direct messages and groups`.

### Task 7: Messages

**Files:**
- Modify: `crates/server/src/messages.rs`, `ws.rs`.
- Create: `crates/server/src/tests/messages.rs`.

**Interfaces:**
- Consumes: Tasks 3–6, `friends::relation`, `uploads::upload_exists`.
- Produces: `messages::handle` for `history`, `send`, `edit`, `delete`, `react`, `pin`, `pins`, `typing` and `read` per PROTOCOL. The send limit uses `Conn.sent`.
- [ ] **Step 1: Write the failing tests:**
  - `history_pages_of_50_and_around`, with 120 messages:
    - no argument returns the newest 50 in ascending order with `hasMore`;
    - `before` pages back;
    - `around: 60` returns the 30 ids ≤ 60 and the 20 after it, with `hasMore:false`.
  - `send_needs_friendship_in_a_dm`: the error text.
  - `send_limit_12_per_5_seconds`: the 13th send gets the error text.
  - `send_trims_cuts_and_checks_attachments`:
    - 4001 characters are cut to 4000;
    - foreign or missing upload urls are dropped;
    - an empty message sends nothing.
  - `reply_only_within_the_same_convo`.
  - `edit_rules`: own `text` messages only; empty text only when the message has attachments; `editedAt` is set.
  - `delete_own_or_as_group_owner`.
  - `react_toggles_keeps_order_and_limits`: the 21st distinct emoji gets the error text; the reaction order is checked.
  - `pin_posts_a_pin_message_and_pins_lists_newest_first`.
  - `typing_skips_the_sending_connection`.
  - `read_never_moves_backwards`.
  - `deleted_reply_target_shows_deleted`.
  - `message_ids_are_never_reused`: delete the newest message and send another; the new id is greater than the deleted one.
- [ ] **Steps 2–5** → commit `feat(server): messages, reactions and pins`.

### Task 8: Desktop shell cleanup

**Files:**
- Modify: `crates/desktop/src/main.rs`, `crates/desktop/Cargo.toml`, `Cargo.lock`, `crates/desktop/tauri.conf.json`, `scripts/test-muhabbet-identity.cjs`.
- Delete: `crates/desktop/src/crypto.rs`, `crypto_attachments.rs`, `crypto_planner.rs`, `identity_recovery.rs`.
  - Also delete `secure_vault.rs`, the `sqlcipher-vault` feature and the optional `libsqlite3-sys` dependency if, as it appears, only the crypto code used them.

**Interfaces:**
- Produces:
  - **The command set the client may call, exactly:** `api_base`, `credential_get`, `credential_set`, `credential_delete`, `credential_get_recovery`, `credential_set_recovery`, `credential_delete_recovery`, `get_start_at_login`, `set_start_at_login`, `check_for_update`, `install_update`, `show_desktop_notification`.
    - Argument shapes are unchanged: `{serverKey, token}`, `{channel}`, `{expectedVersion, channel}`, `{title, body}`, `{enabled}`.
    - Everything else is removed: the crypto commands, `split/restore_identity_recovery`, `credential_*_pending_recovery`, `take_pending_group_invites`, the `ghostchat://invite` deep link (plugin, its config block, the dependency and the `deep-link` feature of single-instance) and `system_languages`.
  - **Embedded server:**
    - It opens its database with `ghostchat_server::open_database`.
    - `is_pre_upgrade_backup_error` shows the dialog with title `Muhabbet başlatılamadı` and message `Muhabbet, yükseltmeden önce yerel verilerinin güvenlik kopyasını yazamadı. Hiçbir şey değiştirilmedi. Diskte yer aç, ardından Muhabbet'i yeniden başlat.`
    - Uploads go to `<app data>/muhabbet-uploads`.
  - **`fn credential_target(server_key: &str, kind: &str) -> Result<Vec<u16>, String>`:**
    - It builds `Muhabbet.Session.<key>` / `Muhabbet.Recovery.<key>`; the 64-hex check stays.
    - The labels are `Muhabbet` and `Muhabbet kurtarma anahtarı`.
    - GhostChat's `GhostChat.*` entries are never touched.
  - **Start at login uses the Run value `Muhabbet`.**
    - `fn run_entry_repair(ghostchat: Option<&str>, muhabbet: Option<&str>, command: &str) -> (bool /*write Muhabbet*/, bool /*delete GhostChat*/)`.
    - It writes when the value `GhostChat` exists, or when `Muhabbet` holds another command.
    - It deletes when `GhostChat` exists.
    - It runs at start-up on Windows with `"<current exe>"`.
  - **User-visible texts become Turkish:**
    - tray `Muhabbet'i aç` / `Çıkış`, tooltip `Muhabbet`;
    - panic dialog `Muhabbet başlatılamadı.`;
    - `install_update` errors `Şu an yüklenecek bir güncelleme yok.` / `Daha yeni bir sürüm yayımlandı. Güncellemeleri yeniden denetle.`;
    - notification error `Bildirim başlığı ve metni gerekli.`;
    - non-Windows start at login `Windows ile başlatma yalnızca Windows'ta var.`;
    - `bundle.shortDescription` `Arkadaşlarınla sohbet` and `longDescription` `Arkadaşlarınla mesajlaş, grup kur, dosya paylaş; sunucunu kendin de kurabilirsin.`
- [ ] **Step 1: Write the failing tests:**
  - in `scripts/test-muhabbet-identity.cjs`, `desktop_commands_are_the_phase1_set`: parse the `generate_handler![…]` list and compare it with the set above;
  - Rust unit tests in `main.rs`:
    - `credential_target_uses_muhabbet_names`;
    - `run_entry_repair_cases` with (GhostChat only), (Muhabbet same), (Muhabbet other), (both), (none).
- [ ] **Steps 2–5:** fail → remove code and unused dependencies → `cargo test --locked -p ghostchat-desktop` and all checks → commit `refactor(desktop): drop MLS crypto and invite links`.

### Task 9: Muhabbet client in the desktop

**Files:**
- **Delete** from `crates/desktop/ui/`: `main.js`, `app.css`, `senate.css`, `wayfinding.css`, `theme-plain.css`, `tokens.css`, `watch-party.js`, `desktop-controls.js`, `ghost-share-client.js`, `group-voice-client.js`, `voice-client.js`, `server-media-client.js`, `server-media-worklet.js`, `audio-engine.js`, `audio-worklet.js`, `call-ringtone.js`, and the folders `vendor/`, `assets/`, `fonts/`.
  - Phase 2 brings back from `main` what calls need.
- **Delete** from `scripts/`: `test-main-logic.cjs`, `test-ui-translations.cjs`, `test-theme-tokens.cjs`, `test-watch-party.cjs`, `test-ghost-share.cjs`, `test-voice-gate.cjs`, `test-audio-browser.cjs`, `test-audio-processing-plan.cjs`, `test-audio-routing.cjs`, `test-server-media.cjs`, `test-media-relay.cjs`, `visual-check.cjs`, `benchmark-denoisers.cjs`, `Test-GhostChatMedia.ps1`.
- **Create:**
  - from the client source: `index.html`, `styles.css`, `ui.js`, `sounds.js`, `emoji.js`, `markdown.js`, `main.js`;
  - new: `crates/desktop/ui/session.js`, `crates/desktop/ui/text.js`, `scripts/dev-web.cjs`, `scripts/test-muhabbet-ui.cjs`.
- **Modify:** `crates/desktop/tauri.conf.json`, CSP only.
  - `img-src 'self' asset: http://asset.localhost data: blob: https: http://127.0.0.1:*`
  - `media-src 'self' asset: http://asset.localhost blob: https: http://127.0.0.1:*`
  - Everything else stays as it is.

**Interfaces:**
- **`session.js`** is pure and touches no DOM at load:
  - `DEFAULT_SERVER = 'https://ghost-cassper.duckdns.org'`, `LEGACY_SERVER = 'https://185.158.151.179'`, `LOCAL_SENTINEL = '__ghostchat_local__'`, `SERVER_KEY = 'ghostchat.server'`.
  - `normBase(s) -> string`.
  - `chooseServer(saved: string|null, localBase: string) -> string`, with GhostChat's rules:
    - the sentinel → `localBase`;
    - empty, a loopback host (`localhost`, `::1`, `127.x.x.x`), `LEGACY_SERVER`, or an invalid URL → `DEFAULT_SERVER`;
    - anything else → `normBase(saved)`.
  - `serverKey(base) -> Promise<string>`: the SHA-256 hex of `normBase(base)`.
  - `createSessionStore({ invoke, storage })`:
    - methods: `load(base) -> {token, recoveryKey}`, `saveToken`, `saveKey`, `clearToken`, `clearKey`;
    - with `invoke` it uses the `credential_*` / `credential_*_recovery` commands with `{serverKey}`;
    - without it, `storage` key `muhabbet.session.<base>`.
  - `startSession({ api, store, base }) -> Promise<{screen: 'app'|'login'|'oldServer'|'offline', message?}>`:
    1. `GET /api/info`: 404 → `oldServer`; a network error → `offline`.
    2. With a saved token, `GET /api/me`: ok → `app`; 401 → `clearToken` and go on; a network error → `offline`.
    3. With a saved key, `POST /api/recover`: ok → `saveToken` → `app`; 401 → `clearKey` → `login`; 429 or a network error → `login` with the message, and the key is kept.
    4. Otherwise → `login`.
  - `mergeUsers(map, users)`: adds and replaces by `id`.
- **`text.js`** is pure and imports nothing (`markdown.js` imports `ui.js`, so Node tests cannot load it):
  - `plainText(text)`, moved from `main.js`;
  - `nameKey(s)`: as in PROTOCOL (`toLowerCase()`, `ı` → `i`, U+0307 removed);
  - `mentionsName(text, name) -> bool`: the PROTOCOL mention rule. `main.js`'s `mentionsMe` uses it, so the highlight matches the server's `mentions` count.
- **`main.js` changes from the client source** (nothing else changes):
  - **Server base.** In Tauri: `chooseServer(localStorage[SERVER_KEY], await invoke('api_base'))`. In a browser: `location.origin`.
  - **Screens.** The app starts through `startSession`.
    - `oldServer` → splash `Sunucu henüz Muhabbet'e geçmedi. Güncellenince kendiliğinden bağlanacağım.`, retried every 30 s.
    - `offline` → splash `Sunucuya ulaşılamıyor, yeniden deneniyor…`, retried with the existing backoff.
  - **Login screen:**
    - One field `Adın`; the invite field only when `/api/info` says `inviteRequired`; the prototype's color dots; and the button `Başla`, which calls `POST /api/register`.
    - When the final `user.name` differs from what was typed: toast `Bu ad alınmıştı, adın: <name>`.
    - After the first sign-up, one dismissible tip: `Anahtarın Ayarlar → Hesabım'da. Başka bilgisayarda açmak için lazım.`
    - The link `Hesabım var` shows the field `Anahtarın` (placeholder `MUH1-…`) and the button `Gir`.
    - When a key is saved for this server: the button `Kayıtlı hesabınla gir`, and the link `Bu bilgisayardan unut`, which deletes the key after the confirm `Anahtarını bir yere kaydetmediysen bu hesaba bir daha giremezsin.`
    - Below the form, in Tauri only: `Sunucu: <host> · Değiştir`.
  - **Server dialog `openServerDialog()`** (Task 10 reuses it):
    - an address field;
    - `Bu bilgisayar`, which saves `LOCAL_SENTINEL`;
    - `Varsayılana dön`, which removes the key.
    - Saving writes `ghostchat.server` and restarts through `startSession`.
  - **WebSocket:**
    - Connect to `/ws`; `onopen` sends `{type:'auth', token}`.
    - On close code 4001, run `startSession` again; it signs out only on a 401.
  - **Users.** Merge user objects from `friendUpdate.user` and `convoUpdated.users` into `S.users` with `mergeUsers`.
  - **Calls.** Calls are not imported or rendered (see the Global Constraints), and `call*` events are ignored.
  - **Upload limit.** 100 MB, with the text `Dosya çok büyük (en fazla 100 MB).`
  - **Notifications.** In Tauri: `invoke('show_desktop_notification', {title, body: plainText(text)})`. In a browser: as in the prototype.
- **`scripts/dev-web.cjs <port> <serverBase>`:** serves `crates/desktop/ui` and proxies `/api`, `/uploads`, `/ws` (upgrade) and `/health` to `serverBase`. Node built-ins only.
- [ ] **Step 1: Write the failing tests** in `scripts/test-muhabbet-ui.cjs`. The helpers are imported through temp `.mjs` copies, so this works on Node 22 without flags.
  - `index.html` has no inline script, no `on…=` attribute and only local `src`/`href`.
  - Every id that `main.js` looks up with `$('#…')` exists in `index.html` or is created by `main.js` itself (`id: '…'` in an `h()` call).
  - The CSP in `tauri.conf.json` has the `img-src` and `media-src` above and no `'unsafe-inline'` in `script-src`.
  - `plainText('a ||gizli|| **b**') === 'a ▮▮▮ b'`.
  - `mentionsName`: `('@İrem selam', 'irem')` and `('@ayşe, bak', 'Ayşe')` are true; `('@ayşe2', 'ayşe')` and `('mail@ayşe.com', 'ayşe')` are false.
  - `chooseServer` cases:
    - sentinel → local;
    - `null`, `http://127.0.0.1:38241` and `https://185.158.151.179/` → default;
    - `https://x.trycloudflare.com/` → `https://x.trycloudflare.com`;
    - `not a url` → default.
  - `startSession` takes every branch above, with a fake `api` and a fake store.
  - The session store round-trips through a fake `storage`, and its Tauri path calls `credential_set` / `credential_set_recovery` with `{serverKey: <64 hex>, token}` on a fake `invoke`.
  - `mergeUsers` adds and replaces.
- [ ] **Steps 2–3:** fail → implement.
- [ ] **Step 4: All checks.** Then run the server with a temp `GHOSTCHAT_DATABASE` (`cargo run -p ghostchat-server`) and `node scripts/dev-web.cjs 5173 http://127.0.0.1:38241`. Open two separate browser sessions (a normal and a private window) and check, writing what you saw into the report:
  - sign-up, including a taken name;
  - "Hesabım var" with the key;
  - friend request and accept;
  - DM and group, including a non-friend member's name;
  - reply, react, edit, pin, image upload;
  - presence;
  - reconnect after a server restart.
- [ ] **Step 5: Commit** `feat(ui): Muhabbet client on the new server`.

### Task 10: Desktop settings and updates

**Files:**
- Create: `crates/desktop/ui/updates.js`.
- Modify: `crates/desktop/ui/main.js`, `index.html`, `styles.css`, `scripts/test-muhabbet-ui.cjs`.

**Interfaces:**
- **`updates.js`** is pure:
  - `updateChannel(storage) -> 'beta'|'stable'`: `'beta'` only when `ghostchat.update.beta` is `'true'`.
  - `gateAction(checkResult | Error) -> 'continue'|'install'`: `install` only for `{configured: true, available: true}`.
- **Mandatory update at start-up** (desktop, before `startSession`), as GhostChat does it:
  - Call `check_for_update({channel})`.
  - When `install`:
    - full-screen `Güncelleme gerekli` / `Muhabbet <version> indiriliyor…`;
    - progress from the `ghostchat:update-progress` event;
    - `install_update({expectedVersion, channel})` (the app restarts);
    - on failure, `Tekrar dene`.
  - A failed check continues, with the toast `Güncellemeler denetlenemedi. İnternete bağlanınca tekrar dene.`
  - Background checks 8 s after start and then every 6 h. When one finds an update, a banner `Yeni sürüm hazır: <version>` appears with `Şimdi güncelle`.
- **Settings sections:**
  - `Profilim` (as in the prototype).
  - `Ses`: sounds on/off only.
  - `Bildirimler`.
  - `Sunucu adresi`: `openServerDialog`.
  - `Hesabım`:
    - `Başka bilgisayarda aç` shows the saved key with `Kopyala`;
    - `Yeni anahtar oluştur` asks first, then calls `POST /api/me/recovery-key` and `saveKey`.
  - `Güncellemeler`: the current version, `Denetle`, the `Beta güncellemeleri` switch (`ghostchat.update.beta`) and install with progress.
  - `Başlangıçta aç`: `get_start_at_login` / `set_start_at_login`.
  - `Çıkış`: `POST /api/logout` and `clearToken`. The key stays, so the login screen offers `Kayıtlı hesabınla gir`.
  - Desktop-only items are hidden in a browser.
- [ ] **Step 1: Write the failing tests:**
  - `updateChannel` with `'true'`, `'false'` and a missing value;
  - `gateAction` with `{configured:true, available:true}`, `{available:false}` and an `Error`;
  - every id that the new settings code looks up exists in `index.html`.
- [ ] **Steps 2–3:** fail → implement.
- [ ] **Step 4: All checks.**
  - In the browser (dev-web), check the settings sections: key show and rotate, server dialog, logout and `Kayıtlı hesabınla gir`.
  - Run `cargo run -p ghostchat-desktop` once. The app must start and its embedded server must answer `/api/info` on the port it listens on (find it with `Get-NetTCPConnection -OwningProcess <pid> -State Listen`).
- [ ] **Step 5: Commit** `feat(ui): settings, server choice and updates`.

### Task 11: Docs and leftovers

**Files:**
- Docs: `README.md`, `docs/FEATURES.md`, `docs/UPDATES.md`, `docs/DEPLOYMENT.md`, `server.env.example`, `docs/VOICE.md`, `SECURITY.md` / `docs/SECURITY.md`.
  - `docs/DEPLOYMENT.md` and `server.env.example`: the variables of the Global Constraints, `GHOSTCHAT_INVITE_CODE`, the `muhabbet-uploads` default, the GhostChat-database fallback, and the proxy headers used for client IPs.
  - `docs/VOICE.md`: calls return in phase 2.
  - `SECURITY.md` / `docs/SECURITY.md`: no MLS, the recovery key, upload links, and the token in the first WebSocket frame.
- `.github/workflows/release.yml`: the release title and notes heading say Muhabbet, and the notes mention the database fallback (spec point 7). Signing and feeds do not change.
- `crates/desktop/scripts/make_icon.ps1`: draws the Muhabbet icon, or is deleted.
- `scripts/start-free-demo-server.ps1` and `scripts/measure-performance.ps1`: update names and texts shown to people. Delete what only measured the old UI.
- `scripts/test-muhabbet-identity.cjs`: assert that `icons/ghostchat.ico` starts with the ICO header `00 00 01 00` and holds a 256 px image.
- [ ] **Step 1: Write the failing test** for the `.ico` check.
- [ ] **Steps 2–5:** changes → all checks → commit `docs: Muhabbet documentation`.
