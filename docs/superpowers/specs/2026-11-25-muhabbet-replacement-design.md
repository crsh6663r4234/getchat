# GhostChat becomes Muhabbet

Date: 2026-11-25, revised the same day. Owner decisions in conversation:
- "muhabbet ile değiştir, mevcut kullanıcılar muhabbete güncellemeyle geçsin"; accounts start fresh.
- First revision kept GhostChat's server. Revised: "server kısmını da Discord gibi yap, grup aramalarını falan, serveri komple değiş" → the server is rewritten, **in Rust** (owner picked the recommended option).
- Sign-in: "kolay olsun", then "kullanıcı adı şifre olmayacak, tembeller için olacak" → no password at all: type a name and you are in.
- Earlier: "sunucular olmasın, DM olsun" (no Discord-style guilds/channels).

## Problem

The owner wants GhostChat replaced by Muhabbet for every existing user through the normal signed update, and wants the backend replaced as well, with Discord-like group calls (voice, camera, screen). The update path is the constraint: desktops trust a Tauri updater key, and standalone servers (5.0.x) update themselves only to a signed `ghostchat-server-windows-x64.exe` that answers `GET /health` with the new version and honours `GHOSTCHAT_EXPECT_VERSION`.

## Goal

Release 6.0.0. After it installs, users have the Muhabbet app (name, look, animations, features) talking to a new Muhabbet server, starting with empty accounts. Desktop updates, standalone-server self-updates, signing and backups keep working, now and for later releases.

## Design

1. **Kept from GhostChat (update and operations contract).** Crate and binary names (`ghostchat-server`, `ghostchat-server-windows-x64.exe`, `ghostchat-desktop`), `self_update.rs`, `startup.rs` (`bind_default`, `run_standalone`, `serve`), the pre-migration backup logic in `database.rs`, `ratelimit.rs`, `/health`, the `GHOSTCHAT_*` environment variables (`BIND`, `DATABASE`, `ATTACHMENT_DIR`, `AUTO_UPDATE`, `UPDATE_CHANNEL`, `TURN_URLS`, `TURN_SHARED_SECRET`), the release workflows, and in the desktop shell: updater, Windows Credential Manager commands, notifications, `api_base`, and the embedded loopback server started with `build_state_with_attachment_dir` + `serve`.
2. **Replaced: the server's API and data.** Everything else in `crates/server` (recovery-key accounts, MLS crypto events, planner, group invites, LiveKit tokens, the old REST API) is removed. The new API is Muhabbet's protocol, already proven by the Node prototype (`ofis/muhabbet/server/server.js`): `GET /api/info`, `POST /api/register|recover|logout`, `GET /api/me`, `POST /api/upload`, `GET /uploads/*`, WebSocket `/ws` (token in the first frame, as GhostChat does, so it never lands in proxy logs) with the same events (init, history, send, edit, delete, react, pin, pins, typing, read, friend*, openDm, closeConvo, createGroup, group*, setStatus, idle, updateProfile, call*). Rust (Axum + sqlx + SQLite), with a new migration set in the new database file.
3. **Accounts, no password.** Sign-up asks for one thing: a name (2–24 characters, Turkish letters allowed, no spaces or `@`). It is the unique, case-insensitive username; if it is taken, the server appends the smallest free number (`ayse` → `ayse2`) and the app shows the final name. The server returns a session token and a recovery key (random, 128 bits, stored only as an Argon2id hash). The desktop saves both in Windows Credential Manager, so the user never types anything again on that PC. Moving to another PC: **Ayarlar → Hesabım → Başka bilgisayarda aç** shows the recovery key with a copy button; on the other PC **Hesabım var** takes that key. Sign-up is never blocked by a "save your key" step; one dismissible tip after the first sign-up says where the key is. Losing the PC without the key loses the account. Account creation is rate-limited (10 per hour per IP); key logins 10 failures per 10 minutes per IP. Invite code is optional: `GHOSTCHAT_INVITE_CODE`; unset means open sign-up (the desktop's own embedded server never asks).
4. **Calls, Discord-like.** A selective forwarding unit (SFU) inside the server: each client opens one WebRTC connection to the server and sends its microphone, camera and screen once; the server forwards them to the others. Users never connect to each other, so nobody learns another person's IP address (GhostChat's privacy promise stays). One-to-one and group calls (groups up to 10 people), camera, screen share, mute/deafen, speaking indicator, join/leave of a running call, ringing. Media uses a UDP port (`GHOSTCHAT_MEDIA_UDP_PORT`, default 38242) and, where the chosen library supports it, ICE over TCP. When media cannot connect at all (for example a server reachable only through a Cloudflare tunnel), audio and screen fall back to GhostChat's WebSocket relay (`media_relay.rs` + `server-media-client.js`, brought back from `main` in phase 2 and re-pointed at the new auth); camera is unavailable in that mode and the UI says so. A spike task picks the Rust WebRTC library (`str0m` or `webrtc-rs`) and proves one forwarded audio + video track on Windows before the call work is planned in detail.
5. **Client.** The Muhabbet client files replace `crates/desktop/ui` (old UI, Watch Party, planner, MLS screens removed). Because the server speaks Muhabbet's protocol, the client keeps its own networking; only `call.js` is rewritten for the SFU, and Settings gains **Sunucu adresi** and **Güncellemeler** (desktop updater, beta toggle). The desktop's MLS crypto code (`crypto.rs`, `crypto_attachments.rs`, `crypto_planner.rs`, `identity_recovery.rs` and their commands) is removed; `secure_vault.rs` stays only if the credential commands need it. What users chose in GhostChat carries over: the server address (`ghostchat.server`, default `https://ghost-cassper.duckdns.org`), the beta channel, start at login, and the mandatory update check at start-up. Muhabbet saves its credentials under new names; GhostChat's saved sessions and recovery keys are neither read nor deleted (the way back).
6. **Name and identity.** `productName` and window title `Muhabbet`, new icon. `identifier` stays `app.ghostchat.desktop`; updater pubkey and endpoints stay; `bundle.windows.wix.upgradeCode` = `37704b92-4bfb-5fa1-a8a3-70a790df294e` (UUID v5 of `GhostChat.exe.app.x64`, Tauri's default for the old name), to be verified against an installed 5.0.3 MSI before release.
7. **Fresh start.** Default database `muhabbet.sqlite` for both the standalone and the embedded server; `ghostchat.sqlite` is never opened, written or deleted (the way back). A standalone server with an explicit `GHOSTCHAT_DATABASE` must not open an old GhostChat database with the new schema: when the configured file contains GhostChat tables, the new server leaves it untouched and uses `muhabbet.sqlite` in the same folder instead, logging this in Turkish and English. That way such servers also update themselves without anyone editing their settings (a refusal would make the self-update health check fail and keep them on 5.x forever). Release notes say this.
8. **Version.** 6.0.0 for desktop and server. Turkish release notes explain the rename, the fresh start and the server change.

## Phases

1. Server core + client without calls (accounts, friends, DMs, groups, messages and all message features, presence, uploads), name/version/fresh DB.
2. Calls: spike, then SFU with voice, camera, screen; WebSocket fallback for audio + screen.
3. Beta release, owner tests the update from 5.0.3 on his PC, then `main`.

6.0.0 is not released to `main` before phase 2 is done: today's users have calls, the update must not take them away.

## Non-goals

Discord-style servers/guilds and channels. Migrating GhostChat accounts or messages. End-to-end encryption (MLS is dropped). LiveKit. Node.js anywhere in the product.

## Tests

- Server: Rust integration tests per protocol area (accounts, friends, DMs, groups, messages, reactions, pins, presence, uploads, calls signalling), the move off an old GhostChat database, and the existing self-update tests kept green.
- Update contract: a test that the server binary still answers `/health` with `SERVER_VERSION` and honours `GHOSTCHAT_EXPECT_VERSION`.
- UI: `node --check` on every UI file; Node tests for pure client helpers.
- Manual: install 5.0.3, update to the 6.0.0 beta: one app in Programs named Muhabbet, sign-up screen, two accounts chat, group call with camera and screen; a 5.0.x standalone server updates itself to 6.0.0.
