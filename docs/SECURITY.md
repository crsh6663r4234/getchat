# Security and privacy (Muhabbet 6.0.0)

Muhabbet is the new name of GhostChat from 6.0.0. This page describes what the code does today; the wire format is [PROTOCOL.md](PROTOCOL.md). To report a vulnerability, follow [../SECURITY.md](../SECURITY.md).

## Messages are not end-to-end encrypted

There is no end-to-end encryption in Muhabbet. GhostChat's experimental MLS encryption (device KeyPackages, identity codes, the opaque crypto-event relay, encrypted attachments and planner items) was removed together with the old client and server. Messages, names, profiles, friend lists and uploaded files are stored as they are on the server. The server operator, and any proxy or tunnel provider that terminates TLS (a Cloudflare tunnel, for example), can read them and sees who talks to whom, and when. Do not use a server you do not trust for sensitive conversations.

## Identity and credentials

- No email address, phone number or password is collected. Sign-up asks for one name.
- The **recovery key** has the form `MUH1-<user id>-<secret>`; the secret is 16 random bytes (128 bits) in lowercase base32. The server stores only an Argon2id hash of the whole key. Login looks the user up by the id in the key and verifies the hash. The key is returned at sign-up and the app saves it; the user can show it again in **Ayarlar → Hesabım → Başka bilgisayarda aç**; asking for a new key replaces the hash, so the old key stops working while sessions stay.
- The **session token** is 32 random bytes (64 hex characters). Only its SHA-256 is stored. The token never goes into a URL: the WebSocket client sends it in the first frame (`{"type":"auth","token":...}`, within 8 seconds), so proxy logs do not see it. HTTP requests send it in the `Authorization` header. Sessions do not expire by themselves; **Çıkış** (`POST /api/logout`) deletes the session.
- The desktop keeps the session and the recovery key in Windows Credential Manager under `Muhabbet.Session.<server>` and `Muhabbet.Recovery.<server>`, one pair per server address. If both are lost, the account is lost.
- GhostChat's stored credentials (`GhostChat.*` entries in Credential Manager) are left untouched: they are neither read nor deleted, so going back to a GhostChat build still works.
- Limits against guessing and abuse: 10 sign-ups per hour and 10 failed key logins per 10 minutes per client address, 12 messages per 5 seconds per connection. Client addresses come from the TCP peer, or from `X-Forwarded-For` when the peer is a loopback or private address (see [DEPLOYMENT.md](DEPLOYMENT.md)). Without such a proxy setup the limits cannot tell users apart. The sign-up and key-login limits are per process and reset when the server restarts. Redis, when configured, adds only a general request limit (200 per second overall, 600 per minute per session or client address) shared across processes; it does not make those two limits shared.
- A server can require an invite code (`GHOSTCHAT_INVITE_CODE`); without one, anyone who reaches the server can create an account.

## Uploads

Uploaded files are stored under a random 32-character name plus a safe extension and are served at `/uploads/<name>` without a sign-in. The only protection is that the name cannot be guessed: anyone who has a link can open the file, and a link that was shared stays valid as long as the file exists. Files are served with `X-Content-Type-Options: nosniff` and a restrictive `Content-Security-Policy`, and as a download (`Content-Disposition: attachment`) unless they are a common image, video or audio type. Uploads are not removed when a message or group is deleted.

## Data on the server and in transit

- Everything is in the server's SQLite database (`muhabbet.sqlite`) and its upload folder (`muhabbet-uploads`), unencrypted. Restrict access to both and to the backups the server writes before migrations and self-updates (`*.bak`); a backup keeps data that was later deleted until the file is deleted.
- The desktop's built-in server listens on loopback only. A standalone server has no TLS listener: put it behind an HTTPS reverse proxy or tunnel, keep its port closed to the internet, and never send Muhabbet traffic over plain HTTP across a network.
- The app has no telemetry. Windows desktop notifications can show message titles on the lock screen.
- Each participant connects separately to the server over DTLS-SRTP, including on TCP fallback. SDP and ICE addresses stay between that client and the server. The server can see participant IP addresses and access audio, camera and screen content. Calls have no end-to-end encryption. RTP header extensions are negotiated per connection.

## Updates and releases

Desktop and server updates are signed with the updater key whose public half is built into the app and the server; see [UPDATES.md](UPDATES.md) and [RELEASE_SECURITY.md](RELEASE_SECURITY.md).

## What happens to GhostChat data

Nothing is changed. The 6.0.0 server opens a GhostChat database once, read-only, to recognise it (it looks for a `conversations` table), and never writes or deletes it; the read-only open does not change the file. It uses `muhabbet.sqlite` in the same folder. The `ghostchat-attachments` folder and GhostChat's Credential Manager entries are not touched either. Nothing is migrated.

## Dependency audit

CI runs `cargo audit` on every push and pull request. Advisories the code cannot reach are listed in `.cargo/audit.toml` with the evidence; today that is `rsa` (RUSTSEC-2023-0071), which is only in `Cargo.lock` because sqlx locks `sqlx-mysql` although the MySQL driver is never compiled. RUSTSEC-2026-0459 (SQLite before 3.54.0 can return stale memory when it opens a database together with a crafted `-wal` file) is fixed, not ignored: no `sqlx` release accepts the fixed `libsqlite3-sys` 0.39, so the workspace patches `libsqlite3-sys` 0.30.1 (the version `sqlx` 0.8 needs) with `vendor/libsqlite3-sys`, whose bundled SQLite is replaced by 3.54.1. `vendor/libsqlite3-sys/GHOSTCHAT_PATCH.md` lists the replaced files, their sources and hashes, and how to drop the patch once `sqlx` accepts `libsqlite3-sys` 0.39 or newer. The test `linked_sqlite_has_wal_stale_memory_fix` (`crates/server/tests/sqlite_version.rs`) fails if the linked SQLite is older than 3.54.0. The patched crate is a local path package, so `cargo audit` does not match the advisory and `.cargo/audit.toml` has no entry for it; removing the patch without upgrading makes the audit fail again.

This project has not had an independent security review or penetration test.
