# GhostChat becomes Muhabbet

Date: 2026-11-25. Owner decisions in conversation: "muhabbet ile değiştir, mevcut kullanıcılar muhabbete güncellemeyle geçsin"; accounts start fresh; approach "Muhabbet arayüzü + GhostChat motoru".

## Problem

The owner built a second chat app, Muhabbet (Tauri + vanilla JS client, Node server, prototype in `ofis/muhabbet`). He wants it to replace GhostChat for every existing user, delivered through GhostChat's normal signed update. Muhabbet's own Node server cannot ride GhostChat's update path (the standalone server self-updates only to a signed `ghostchat-server-windows-x64.exe` that answers `/health`, and the desktop embeds the Rust server).

## Goal

After installing the next release, a GhostChat user has an app called **Muhabbet**: Muhabbet's look, animations and feature set, starting with an empty account list. Updates, signing, the embedded local server and the standalone server's self-update keep working exactly as today.

## Design

1. **Engine stays.** `crates/server` (Axum + SQLite), the desktop Rust shell (`crates/desktop/src`), the updater, the release workflows and the voice/media transport files (`voice-client.js`, `group-voice-client.js`, `server-media-client.js`, `audio-engine.js`, worklets) are kept. Calls stay relay-only (TURN / LiveKit / server relay); Muhabbet's peer-to-peer call code is **not** brought over, because it would expose users' IP addresses, which GhostChat deliberately prevents.
2. **UI is replaced.** `crates/desktop/ui/index.html`, `main.js` and the CSS are replaced by the Muhabbet client (`ui.js`, `sounds.js`, `emoji.js`, `markdown.js`, `main.js`, `styles.css`), rewritten to talk to the GhostChat API (`/v1/...` REST + `/v1/ws`) instead of Muhabbet's Node protocol. Muhabbet's call screen drives the existing GhostChat voice clients.
3. **Feature set = Muhabbet's.** Friends (online / all / pending / add), direct and group chats, replies, reactions, edit, delete, pins, @mentions, emoji picker, markdown and spoilers, unread counts and "new" line, typing, attachments, status menu (online / idle / dnd / invisible + custom status), profile card, settings, Ctrl+K switcher, sounds and animations, voice calls with screen share. GhostChat-only screens that Muhabbet does not have (MLS encryption, planner, Watch Party, saved messages, search, block/report, data export) are removed from the UI. Their server endpoints stay untouched so nothing breaks for an old client talking to a new server.
4. **Server additions** (small, with tests): presence gains `idle` (auto after 10 minutes) and a custom status text; group icon if missing. Camera video calls are a **later phase** (GhostChat's relay carries audio + screen only).
5. **Accounts.** Keep GhostChat's account model (display name + username + recovery key, session in Windows Credential Manager). Muhabbet's password + invite code are not brought over.
6. **Fresh start.** The desktop's embedded server and the standalone server switch to a new default database file (`muhabbet.sqlite`); the old `ghostchat.sqlite` is left on disk untouched (a way back exists). The desktop clears the stored GhostChat session on first start of the Muhabbet version, so everyone lands on the sign-up screen. A standalone server with an explicit `GHOSTCHAT_DATABASE` keeps using it unless the operator changes it; this is documented in the release notes.
7. **Name and identity.** `productName` and window title become `Muhabbet`, new icon. `identifier` stays `app.ghostchat.desktop` and the updater pubkey/endpoints stay, so the update installs over GhostChat. The MSI upgrade code must stay the old one: set `bundle.windows.wix.upgradeCode` to `37704b92-4bfb-5fa1-a8a3-70a790df294e` (UUID v5 of `GhostChat.exe.app.x64`, Tauri's default for the old name). **Must be verified** against the installed 5.0.3 MSI before release, otherwise Windows would install Muhabbet next to GhostChat instead of replacing it.
8. **Version.** `6.0.0` for desktop and server; release notes in Turkish explain the change and the fresh start.

## Rollout

Beta channel first (`beta` branch, prerelease), tested on the owner's PC with two accounts, then `main`.

## Non-goals

No account or message migration (owner chose a fresh start). No Node server. No peer-to-peer calls. No camera video in this phase. No changes to signing keys or update feeds.

## Tests

- Server: unit tests for the new presence values and custom status; existing `cargo test -p ghostchat-server` stays green.
- UI: `node --check` on every UI file; `scripts/test-*.cjs` updated or replaced for the new UI.
- Manual: install 5.0.3, update to the 6.0.0 beta, confirm one app (no duplicate in Programs), Muhabbet name, sign-up screen, two accounts chat, react, pin, call with screen share.
