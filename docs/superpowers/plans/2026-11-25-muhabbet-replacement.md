# GhostChat becomes Muhabbet Implementation Plan

> **Superseded (2026-11-25):** closed after Task 2, when the owner asked for the server to be rewritten as well. The work continues in `2026-11-25-muhabbet-phase1.md` and the later phase plans.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship release 6.0.0 in which the GhostChat desktop app is replaced by the Muhabbet client (name, look, features), running on the unchanged GhostChat server, update and voice engine, with a fresh empty database.

**Architecture:** The Rust server and desktop shell stay. `crates/desktop/ui` gets the Muhabbet client files; a new adapter module `gc.js` turns GhostChat REST/WebSocket data into the shapes the Muhabbet UI already renders, so the UI files change little. Calls use the existing `voice-client.js` / `group-voice-client.js` behind Muhabbet's call screen.

**Tech Stack:** Rust (Axum, sqlx, SQLite), Tauri 2, vanilla ES modules, Node `vm`/`assert` test scripts.

**Spec:** `docs/superpowers/specs/2026-11-25-muhabbet-replacement-design.md`

**Source of the Muhabbet client:** `C:\Users\Casper\Desktop\ofis\muhabbet\app\src\` (`index.html`, `styles.css`, `ui.js`, `sounds.js`, `emoji.js`, `markdown.js`, `main.js`, `call.js`). `call.js` is NOT copied (peer-to-peer). The old GhostChat UI stays readable in git (`git show main:crates/desktop/ui/main.js`) and is the reference for every API call, credential command and voice-client hook.

## Global Constraints

- Version `6.0.0` everywhere `scripts/bump-version.cjs` / `scripts/test-version-sync.cjs` check.
- `productName` and window title `Muhabbet`; `identifier` stays `app.ghostchat.desktop`; updater `pubkey` and `endpoints` unchanged; `bundle.windows.wix.upgradeCode` = `37704b92-4bfb-5fa1-a8a3-70a790df294e`.
- New default database file name `muhabbet.sqlite` for the standalone server (`GHOSTCHAT_DATABASE` unset) and for the desktop's embedded server. `ghostchat.sqlite` is never deleted or written. The desktop's local crypto store path in `crypto.rs` is not touched.
- No server endpoint is removed or changes shape; additions only.
- Calls stay relay-only: no code may create an `RTCPeerConnection` with non-relay ICE.
- UI text is Turkish only. CSP in `tauri.conf.json` stays as is: no inline `<script>`, no remote scripts.
- Green before every commit: `cargo fmt --all -- --check`, `cargo test --locked -p ghostchat-server` (server tasks), `for f in scripts/test-*.cjs; do node "$f"; done`, `for f in crates/desktop/ui/*.js; do node --check "$f"; done`, `git diff --check`.

## Review Focus

- A user updating from 5.0.3 with a saved session: the token is unknown to the new database; the app must land on the sign-up screen, not an error loop. Test in Task 4.
- Server address in Settings pointing at an old 5.x standalone server: idle/custom status calls get 4xx; the UI must keep working with presence `online/dnd/invisible` only. Test in Task 4.
- A message from a conversation that is not loaded yet (WebSocket `message` before `GET /conversations`): unread count must rise and the conversation must appear in the sidebar. Test in Task 4.
- Incoming call while the app shows the friends page: ring overlay, accept opens the conversation and joins. Test in Task 6.
- Spoiler text in reply previews and desktop notifications must stay hidden. Test in Task 5.

---

### Task 1: Server — idle presence and custom status

**Files:**
- Create: `crates/server/migrations/0034_presence_idle_custom_status.sql`
- Modify: `crates/server/src/users.rs` (`list_presence`, `update_presence`, `broadcast_presence`), `crates/server/src/tests.rs`

**Interfaces:**
- Produces: `PUT /v1/me/presence` body `{ "mode": "online"|"idle"|"dnd"|"invisible", "custom_status"?: string|null }` (custom_status ≤ 80 chars, trimmed, empty → null; omitted field = unchanged). `GET /v1/me/presence` rows gain `custom_status`. WS `presence_updated` gains `custom_status`. Friends see `invisible` as `offline` exactly as today; `custom_status` is hidden from friends while invisible.

- [ ] **Step 1: Failing tests** in `tests.rs`: `presence_accepts_idle` (PUT idle → GET shows `idle` to a friend), `presence_custom_status_roundtrip` (set "🎮 oyunda" → friend GET and WS event carry it; 81 chars → 400), `presence_custom_status_hidden_when_invisible`.
- [ ] **Step 2:** `cargo test --locked -p ghostchat-server presence` → FAIL.
- [ ] **Step 3:** Migration rebuilds `user_presence` with `mode CHECK (mode IN ('online','idle','invisible','dnd'))` and `custom_status TEXT NULL` (copy rows). Update the three functions.
- [ ] **Step 4:** All server tests pass; `cargo fmt --all -- --check`.
- [ ] **Step 5:** Commit `feat(server): idle presence and custom status`.

### Task 2: Fresh database, name, version and installer identity

**Files:**
- Modify: `crates/server/src/main.rs:25`, `crates/desktop/src/main.rs:764`, `crates/desktop/tauri.conf.json`, `crates/*/Cargo.toml` + `Cargo.lock` (via `node scripts/bump-version.cjs 6.0.0`), `crates/desktop/icons/` (Muhabbet icon: orange rounded square `#f0883e` with white "M", generated as `.ico` 16–256 px), `.github/workflows/release.yml` and `release-beta.yml` (only asset names / text that say GhostChat in user-facing release notes; signing and feeds untouched), `scripts/test-release-workflows.cjs`.

**Interfaces:**
- Produces: default DB `muhabbet.sqlite`; `productName: "Muhabbet"`; `bundle.windows.wix.upgradeCode`.

- [ ] **Step 1: Failing test** in `scripts/test-release-workflows.cjs` (or a new `scripts/test-muhabbet-identity.cjs`): asserts `tauri.conf.json` has productName `Muhabbet`, identifier `app.ghostchat.desktop`, the exact upgradeCode, unchanged pubkey and endpoint; and that both `main.rs` files default to `muhabbet.sqlite` and contain no `"ghostchat.sqlite"` default.
- [ ] **Step 2:** Run it → FAIL.
- [ ] **Step 3:** Make the changes. Release notes text (Turkish) added to `release.yml` body: GhostChat artık Muhabbet; herkes yeniden kayıt olur; eski veriler `ghostchat.sqlite` dosyasında silinmeden durur; `GHOSTCHAT_DATABASE` ayarlı sunucular aynı dosyayı kullanmaya devam eder.
- [ ] **Step 4:** All checks green (version sync test included).
- [ ] **Step 5:** Commit `feat: rename to Muhabbet 6.0.0 with a fresh database`.

### Task 3: Muhabbet UI files in place, static shell

**Files:**
- Delete: `crates/desktop/ui/main.js`, `app.css`, `senate.css`, `wayfinding.css`, `theme-plain.css`, `tokens.css`, `watch-party.js`, `desktop-controls.js` (keep if the window controls are needed: check `tauri.conf.json` decorations — they are default, so delete), and the tests that only test them: `scripts/test-main-logic.cjs`, `test-ui-translations.cjs`, `test-theme-tokens.cjs`, `test-watch-party.cjs`, `visual-check.cjs`. Keep every voice/media file and its tests.
- Create (copied from the Muhabbet source, then edited): `index.html`, `styles.css`, `ui.js`, `sounds.js`, `emoji.js`, `markdown.js`. `index.html` loads `livekit-client` (vendor), `audio-engine.js`, `voice-client.js`, `group-voice-client.js`, `server-media-client.js` the same way the old `index.html` did, then `main.js` as a module. Remove the "Sunucu adresi" field from the login form (it moves to Settings, Task 7).
- Login screen becomes two tabs: **Kayıt ol** (görünen ad, kullanıcı adı) and **Kurtarma anahtarıyla giriş** (anahtar). After sign-up a modal shows the recovery key with a copy button and the warning "Bu anahtarı kaybedersen hesabın da kaybolur" and must be confirmed before continuing.
- Test: `scripts/test-muhabbet-ui.cjs` (new): `node --check`-level load of every module in `vm` with a stub DOM is not required; it asserts `index.html` has no inline script, references only local files, and contains the element ids the old Muhabbet `main.js` uses (`#splash`, `#login`, `#app`, `#convo-list`, `#messages`, `#composer`, `#call-stage`, `#voice-bar`, `#ring-root`, `#settings-root`, `#modal-root`, `#toasts`).
- [ ] Failing test → copy/edit files → green → commit `feat(ui): Muhabbet interface files`.

### Task 4: `gc.js` adapter — GhostChat API in Muhabbet shapes

**Files:**
- Create: `crates/desktop/ui/gc.js`
- Test: `scripts/test-muhabbet-ui.cjs` (mapping functions are pure and run in Node)

**Interfaces:**
- Produces (ES module exports):
  - `createClient({ invoke, onEvent }) -> client` with `client.start()`, `client.signUp({displayName, username}) -> {recoveryKey}`, `client.recover(key)`, `client.logout()`, `client.request(path, opts)`; reads base URL with `invoke("api_base")` and the token with the `credential_*` commands exactly as the old `main.js` (`git show main:crates/desktop/ui/main.js`, lines 1160–1290). A 401 on start clears the stored token and resolves to `{ signedOut: true }`.
  - `onEvent` receives Muhabbet event objects: `{type:'init', me, users, friends, convos}`, `message`, `messageUpdated`, `messageDeleted`, `typing`, `userUpdated`, `friendUpdate`, `convoUpdated`, `convoRemoved`, `callRing`, `callUpdate`, `error` — the same field names Muhabbet's `main.js` handles today (see its `onEvent`), so `main.js` changes stay small.
  - Pure mappers (exported for tests): `mapUser(gcUser, presenceRow) -> {id, name, username, color, avatar, about, status, customStatus, createdAt}`, `mapConvo(gcConversation, meId) -> {id, kind:'dm'|'group', name, icon, ownerId, members, lastActivity, lastReadId, unread, lastMessageId, hidden:false, call:null}`, `mapMessage(gcMessage) -> {id, convoId, userId, kind:'text', text, attachments, reply, reactions:[{emoji, users}], pinned, editedAt, createdAt}`, `statusFromPresence(mode) -> 'online'|'idle'|'dnd'|'offline'`.
  - Actions with the Muhabbet names: `sendMessage(convoId, {text, attachments, replyTo})`, `editMessage`, `deleteMessage`, `react`, `pin`, `history(convoId, {before})`, `markRead`, `typing`, `friendRequest(username)`, `friendRespond(userId, accept)`, `friendRemove`, `openDm(userId)`, `createGroup(userIds, name)`, `groupAdd`, `groupLeave`, `groupRemove`, `groupRename`, `setPresence(mode, customStatus)`, `updateProfile`, `upload(convoId, file, onProgress)`.
  - IDs stay GhostChat's strings; Muhabbet `main.js` must not assume numbers (fix every `Number(...)` / `>` comparison on ids; message order comes from the server order and `created_at`).
- [ ] **Step 1: Failing tests** for each mapper with fixtures copied from real server JSON (take them from `crates/server/src/tests.rs` responses), plus the three Review Focus cases owned here: stale token → `{signedOut:true}` and credential deleted; presence PUT 400 with `idle` → falls back to `online` without throwing; WS `message` for an unknown conversation → emits `convoUpdated` (fetched) before `message`.
- [ ] Steps 2–5: fail → implement → pass → commit `feat(ui): GhostChat adapter for the Muhabbet client`.

### Task 5: Muhabbet `main.js` on the adapter

**Files:**
- Create: `crates/desktop/ui/main.js` from the Muhabbet `main.js`, with: networking (`api`, `connect`, `uploadFile`, `send`) replaced by `gc.js`; login/sign-up per Task 3; ids as strings; desktop notifications via `invoke("show_desktop_notification")`; external links via the opener the old UI used; Muhabbet's `CallManager` usage replaced by the Task 6 interface.
- Test: `scripts/test-muhabbet-ui.cjs`: export `plainText` from `main.js`'s helpers (move it to `markdown.js` as `plainText(text)`) and assert `plainText('a ||gizli|| **b**') === 'a ▮▮▮ b'`; notifications use `plainText`.
- [ ] Failing test → implement → `node --check` all UI files → manual run (`cargo run -p ghostchat-desktop`, two accounts via a second profile or the standalone server in a browser is not possible — use two PCs or two Windows users; at minimum one account + friend request flow against a local standalone server) → commit `feat(ui): Muhabbet client on the GhostChat engine`.

### Task 6: Calls in Muhabbet's call screen

**Files:**
- Create: `crates/desktop/ui/calls.js`
- Modify: `main.js` call section

**Interfaces:**
- Produces: `createCalls({ client, invoke, onChange }) -> { join(convoId), leave(), accept(convoId), decline(convoId), setMuted(b), setDeafened(b), toggleScreen(), state() }`; `state()` returns `{ convoId, participants:[{userId, muted, deafened, screen, speaking}], local:{muted, deafened, screen}, connected }`. DMs use `createVoiceClient`, groups use `createGroupVoiceClient`, wired exactly like the old `main.js` (`git show main:crates/desktop/ui/main.js` around `createVoiceClient` and lines 4100–4160). Camera buttons are hidden (spec: later phase).
- [ ] Failing test: in `scripts/test-muhabbet-ui.cjs`, `calls.js` with stubbed voice clients — incoming ring event while on the friends page produces `callRing`; `accept` calls the DM voice client's accept; `state()` mapping. → implement → pass → commit `feat(ui): calls through the existing relay voice engine`.

### Task 7: Settings, updates and docs

**Files:**
- Modify: `main.js` settings sections; `README.md`, `docs/FEATURES.md`, `docs/UPDATES.md` (name, fresh start, removed features).
- Settings sections: Profilim, Ses ve görüntü (devices, push-to-talk and noise filter toggles the voice clients already read via `api.getSettings()`), Bildirimler, **Sunucu adresi**, **Güncellemeler** (`check_for_update` / `install_update` with the beta toggle, exactly as the old UI), **Hesap** (kurtarma anahtarını göster/yenile via `/v1/me/recovery-key`, diğer oturumları kapat, hesabı sil), Çıkış.
- [ ] Failing test: `scripts/test-muhabbet-ui.cjs` asserts `main.js` references `check_for_update`, `install_update` and `/v1/me/recovery-key` (update path cannot be silently dropped). → implement → all checks → commit `feat(ui): settings, updates and docs for Muhabbet`.

### Task 8: Whole-branch verification

- [ ] All Global Constraints checks green.
- [ ] `cargo build --release -p ghostchat-desktop` on Windows; install GhostChat 5.0.3 MSI, read its UpgradeCode (`Get-CimInstance Win32_Product` / registry `Uninstall` key), confirm it equals `37704b92-4bfb-5fa1-a8a3-70a790df294e`; then install the 6.0.0 MSI over it and confirm one entry in Programs, named Muhabbet.
- [ ] Push branch `beta` (owner approves), let `release-beta.yml` publish, update the owner's PC through **Güncellemeler → Beta**.
