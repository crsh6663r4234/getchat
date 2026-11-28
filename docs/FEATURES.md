# Feature checklist (Muhabbet 6.0.0, phase 1)

The contract behind these features is [PROTOCOL.md](PROTOCOL.md).

## Implemented

- Windows Tauri 2 desktop shell with a Turkish interface, a minimize-to-tray window and an optional per-Windows-user launch-at-sign-in setting.
- Sign-up with one name (2-24 characters, no spaces or `@`; Turkish letters allowed). Names are unique without regard to case, and `İ`, `I`, `i` and `ı` count as the same letter. A taken name gets the smallest free number (`ayse` becomes `ayse2`) and the app shows the final name.
- No password. The server returns a session token and a recovery key (`MUH1-...`). The key can be shown and replaced in **Ayarlar → Hesabım → Başka bilgisayarda aç**; a new key makes the old one stop working. On another PC, **Hesabım var** takes the key.
- Optional invite code (`GHOSTCHAT_INVITE_CODE`); the desktop's own built-in server never asks for one.
- Windows Credential Manager storage of the session and the recovery key on the desktop, scoped to each configured server, under `Muhabbet.*` names. GhostChat's `GhostChat.*` entries are not touched.
- Friend requests by name, accept, decline, cancel and remove; direct messages only between friends.
- Groups of up to 10 members with an owner (who can remove members), a name and an icon; members add their friends and can leave; ownership passes on when the owner leaves.
- Messages up to 4000 characters with replies, edit and delete (own messages; a group owner can delete any message in the group), reactions (up to 20 distinct per message), pins, mentions in groups, typing indicators, unread counts and read positions.
- Image, video and file attachments (up to 100 MB each, 10 per message) streamed to disk and served under unguessable names with video seeking.
- Presence: online, idle (after 10 minutes of inactivity), do not disturb, invisible, and a custom status. Profile colour, photo and about text.
- Desktop notifications while the app is running, **Ayarlar → Sunucu adresi** to choose the server, and **Ayarlar → Güncellemeler** for the signed updater and the beta channel.
- A loopback-only server embedded in the desktop process, and a separately deployable Windows server executable that updates itself from signed GitHub releases (`GHOSTCHAT_AUTO_UPDATE=false` turns it off).
- Automatic database backups before one-way schema migrations and before a server self-update.
- A GhostChat database named in `GHOSTCHAT_DATABASE` is left untouched; the server uses `muhabbet.sqlite` in the same folder.

## Not implemented

- Voice, camera and screen-share calls, and everything built on them (Watch Party): planned for phase 2. The server ignores `call*` messages.
- End-to-end encryption. GhostChat's experimental MLS encryption was removed.
- Message search, account export, account deletion, blocking and reporting.
- Moving GhostChat accounts or messages: everyone signs up again.
- Offline push notifications, communities or channels, moderation tools, audit logs.
- Scheduled database backups (only the pre-migration and pre-update copies are automatic).
