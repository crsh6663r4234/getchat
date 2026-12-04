# Muhabbet protocol, version 1

The contract between the Muhabbet client (`crates/desktop/ui`) and the Muhabbet server (`crates/server`). It is derived from the Node prototype (`ofis/muhabbet/server/server.js`), with the account and privacy changes from `docs/superpowers/specs/2026-11-25-muhabbet-replacement-design.md`.

## Conventions

- JSON in UTF-8. IDs are positive integers (SQLite row ids). Times are milliseconds since the Unix epoch.
- User-visible error texts are Turkish. HTTP errors are `{"error": "<text>"}` with the status code given below.
- `clean(s, max)`: remove the control characters U+0000–U+0008, U+000B–U+001F and U+007F, trim whitespace, cut to `max` characters (Unicode scalar values, not bytes).
- `nameKey(s)`: Unicode lowercase, then `ı` becomes `i` and U+0307 (combining dot above) is removed, so `I`, `ı`, `i` and `İ` match (`İrem`, `irem` and `IREM` are one name). Two names are the same (`sameName`) when their `nameKey` is equal.

| Limit | Value |
| --- | --- |
| User name | 2–24 characters after `clean`, no whitespace, no `@` |
| About / custom status / group name | 190 / 80 / 40 characters |
| Message text | 4000 characters (longer is cut) |
| Attachments per message | 10 |
| Upload size | 100 MB |
| Group members | 10 |
| Distinct reactions per message | 20 |
| Reaction emoji | 1–16 characters, no whitespace or control characters, no ASCII letters or digits, at least one code point ≥ U+2100 or © ® |
| Messages sent | 12 per 5 seconds per connection |
| Sign-ups | 10 per hour per client IP |
| Failed key logins | 10 per 10 minutes per client IP, then 429 for the rest of the window |
| Uploads | 60 per hour per user |
| Open WebSocket connections | 8 per user |
| `react`, `edit`, `friendRequest`, `friendRespond`, `friendRemove` | 30 per minute per user, all connections together |
| `typing` forwarded | once per 3 seconds per user and conversation |

## HTTP

CORS on every response: `Access-Control-Allow-Origin: *`, `Access-Control-Allow-Headers: Authorization, Content-Type, X-File-Name`, `Access-Control-Allow-Methods: GET, POST, OPTIONS`; `OPTIONS` answers 204. Authenticated calls send `Authorization: Bearer <token>`; a missing or unknown token is 401 `Oturum geçersiz.`. Other errors: 404 `Bulunamadı.`, 429 `Çok fazla istek. Biraz sonra tekrar dene.` (the shared request limit), 500 `Sunucu bu isteği tamamlayamadı.`, 503 `Sunucu şu an hizmet veremiyor.`.

**Client IP** (for the limits): the TCP peer address. When the peer is a loopback or private address (a reverse proxy or tunnel in front of the server, see `docs/DEPLOYMENT.md`), it is the last valid address in `X-Forwarded-For`, else `CF-Connecting-IP`, else `X-Real-IP`, else the peer. The limits count an IPv6 client by its /64 prefix, because a provider gives one household or server a whole /64; an IPv4-mapped IPv6 address counts as its IPv4 address.

| Request | Answer |
| --- | --- |
| `GET /health` | Unchanged from GhostChat (reports `SERVER_VERSION`; the self-updater depends on it). |
| `GET /api/info` | `{name: "Muhabbet", version, inviteRequired, iceServers}`; `iceServers` is `[]`. |
| `POST /api/register` `{name, invite?, color?}` | `{token, recoveryKey, user}`. 400 for an invalid name (`Ad en az 2 harf olmalı.` / `Adda boşluk veya @ olamaz.`), 403 `Davet kodu yanlış.` when `GHOSTCHAT_INVITE_CODE` is set and does not match, 429 `Çok fazla deneme. Biraz sonra tekrar dene.` |
| `POST /api/recover` `{key}` | `{token, user}`. 401 `Anahtar geçersiz.`, 429 as above. |
| `POST /api/logout` | `{ok: true}`; deletes the calling session. |
| `GET /api/me` | `{user}` |
| `POST /api/me/recovery-key` | `{recoveryKey}`; the old key stops working, sessions stay. |
| `POST /api/upload` (raw body, header `X-File-Name`: URI-encoded original name) | `{url, name, size, type}`. 400 `Dosya boş.`, 413 `Dosya çok büyük (en fazla 100 MB).`, 429 `Çok fazla yükleme. Biraz sonra tekrar dene.` past 60 uploads in an hour (the session is checked first, then this limit, before the body is stored). |
| `GET /uploads/<32 hex>[.<ext>]` | The file, no auth (names are unguessable). Headers: `Content-Type` from the extension (unknown: `application/octet-stream`), `X-Content-Type-Options: nosniff`, `Cache-Control: public, max-age=31536000, immutable`, `Content-Security-Policy: default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'`, and `Content-Disposition: attachment` unless the extension is one of png jpg jpeg gif webp mp4 webm mp3 ogg wav. 404 otherwise. |

**Sign-up.** `name` is cleaned and checked. If another user has `sameName`, the server tries `name2`, `name3`, … (cutting the base so the result stays within 24 characters) and uses the first free one; `user.name` in the answer is the final name. `color` is used when it is `#rrggbb`, otherwise one of `#e8590c #2f9e44 #1971c2 #c2255c #7048e8 #0c8599 #e67700 #5c940d` at random.

**Recovery key.** Format `MUH1-<user id>-<secret>`, the secret being 16 random bytes as lowercase RFC 4648 base32 without padding (26 characters). Only an Argon2id hash of the whole key is stored; login looks the user up by the id in the key and verifies the hash.

**Session token.** 32 random bytes as 64 hex characters; only its SHA-256 is stored.

**Uploads.** The stored name is 32 random hex characters plus the original extension when it matches `^\.[a-z0-9]{1,8}$` (lowercased). A missing or blank `X-File-Name` gives the file the display name `dosya` (the `name` in the answer). The body is streamed to `GHOSTCHAT_ATTACHMENT_DIR` (default `muhabbet-uploads` next to the database; the desktop passes its own folder), never held whole in memory; a failed or too large upload leaves no file behind. `type` is the content type of the extension: png `image/png`, jpg and jpeg `image/jpeg`, gif `image/gif`, webp `image/webp`, mp4 `video/mp4`, webm `video/webm`, mov `video/quicktime`, mp3 `audio/mpeg`, ogg `audio/ogg`, wav `audio/wav`, pdf `application/pdf`, txt `text/plain; charset=utf-8`, zip `application/zip`, anything else `application/octet-stream`. `GET /uploads/*` answers `Range` requests (video seeking). Message attachments must use a `url` matching `^/uploads/[a-f0-9]{32}(\.[a-z0-9]{1,8})?$` whose file exists; others are dropped. A sweep at start-up and every hour deletes uploads older than 24 hours that no message attachment, user avatar or conversation icon references, and unfinished uploads (`<random>.upload.part`) older than 1 hour; a message sent later with a swept url drops it as above.

## WebSocket

Connect to `/ws` and send `{"type": "auth", "token": "<token>"}` as the first frame within 8 seconds (tokens never go into URLs, which proxies log). No first frame, or a malformed one: the server closes with code 1008. An unknown token: code **4001**; the client then asks `GET /api/me` and treats only a 401 there as a lost session. Frames are JSON text, at most 256 KB from the client. The server pings every 30 seconds and closes a connection that has sent nothing (not even a pong) for 90 seconds. A user may have several connections, at most 8: a 9th is closed with 1008 before `init`. Every event for a user goes to all of them unless stated otherwise. Unknown message types and messages that fail a permission check are ignored, unless an `error` event is named.

### Objects

- **User** `{id, name, color, avatar, about, customStatus, status, createdAt}`. `avatar` is an upload url or null. `status` for oneself is the chosen preference (`online`, `idle`, `dnd`, `invisible`); for others it is `offline` when the user has no live connection or chose `invisible`, `idle` when the preference is `online` and the user counts as idle (see `idle` below), otherwise the preference. Others see `customStatus` as `""` while the status they see is `offline`.
- **Related users** of U: U, every user with a friendship row with U (pending or accepted), and every member of every conversation U belongs to. A client only ever receives user objects and user events for its related users.
- **Presence users** of U: U, every user with an accepted friendship with U, and every member of every group U belongs to. A pending row or a DM alone does not make a presence user. A related user who is not a presence user sees U as `offline` with `customStatus` `""` (in `init`, `convoUpdated` and `friendUpdate`) and gets no `userUpdated` about U.
- **Convo** `{id, kind, name, icon, ownerId, members, lastActivity, lastReadId, hidden, unread, mentions, lastMessageId, call}`. `kind` is `dm` or `group`; `members` are user ids in join order; `unread` counts messages after `lastReadId` not sent by the viewer; `mentions` (groups only, else 0) counts those of them that mention the viewer: in `nameKey(text)`, an `@` at the start or after whitespace, then `nameKey(viewer name)`, then the end of the text or a character that is not a letter or digit (so `@ayşe2` and `mail@ayşe.com` do not mention `ayşe`; `@Ayşe,` does); `call` contains the current room or null.
- **Message** `{id, convoId, userId, kind, text, attachments, reply, editedAt, pinned, createdAt, reactions}`. `kind` is `text`, `system`, `call` or `pin`. `reply` is null, `{id, userId, text, hasAttachments}` (text cut to 200 characters) or `{id, deleted: true}`. `reactions` is `[{emoji, users}]`, emoji in order of first use, users in reaction order. System text is JSON `{action: "created"|"added"|"left"|"removed"|"renamed", users?, name?}`; pin text is JSON `{messageId}`; call text is JSON `{ended, duration?}`.
- **Attachment** `{url, name, size, type, spoiler}` (`name` cleaned to 120, `type` to 80).

### Server events

| Event | When |
| --- | --- |
| `init {me, users, friends, convos, iceServers}` | First frame of every connection. `users`: related users; `friends`: `[{userId, relation, since}]` with relation `friend`, `outgoing` or `incoming`; `convos`: every conversation of the user, hidden ones included, newest activity first. |
| `history {convoId, messages, hasMore, before, around}` | Answer to `history`, messages in ascending id order. |
| `message {message}` | To all members. |
| `messageUpdated {message}`, `messageDeleted {id, convoId}` | To all members. |
| `pins {convoId, messages}` | Answer to `pins`, newest first. |
| `typing {convoId, userId}` | To members' connections except the sending connection. |
| `userUpdated {user}` | To the user and every presence user with a live connection, when profile, status preference, custom status, idle state or online/offline changes. While U's preference is `invisible`, the update for a connection opening or closing (and the idle change that comes with it) goes only to U's own connections. |
| `friendUpdate {userId, relation, user?, from?, accepted?}` | `relation` null means the row is gone. `user` (as the receiver sees it) is present whenever `relation` is not null; while the row is pending it shows `status` `offline` and `customStatus` `""`. |
| `friendResult {ok, message}` | Answer to `friendRequest`. |
| `convoUpdated {convo, users, open?}` | `users`: member user objects as the receiver sees them. `open: true` asks the client to show the conversation. |
| `convoRemoved {convoId}` | The receiver is no longer a member. |
| `error {message}` | A refused action, text given below. |

### Client messages

- `history {convoId, before?, around?}`: `before` → up to 50 messages with smaller id (no `before`: the newest 50), `hasMore` = 50 returned. `around` → up to 30 messages with id ≤ `around` and up to 20 after it, `hasMore` false.
- `send {convoId, text, attachments, replyTo}`: rate limit → error `Çok hızlı yazıyorsun, biraz bekle.`; in a DM the two must be friends, else error `Mesaj göndermek için arkadaş olmanız gerekiyor.`; text cut to 4000 and trimmed; nothing sent when both text and attachments are empty; `replyTo` kept only when it is a message of the same conversation. **Posting a message** (also for system/pin/call messages): insert, set the conversation's `lastActivity`, move the sender's read position to it, un-hide every member that had it hidden and send each of them `convoUpdated` first, then `message` to all members.
- **Action limit**: `react`, `edit`, `friendRequest`, `friendRespond` and `friendRemove` share 30 per minute per user over all connections, checked before anything is written. Past it: `react` and `edit` → error `Çok hızlı yazıyorsun, biraz bekle.`; `friendRequest` → `friendResult` with ok false and `Çok hızlı yapıyorsun, biraz bekle.`; `friendRespond` and `friendRemove` → error `Çok hızlı yapıyorsun, biraz bekle.`.
- `edit {id, text}`: own `text` messages only; empty text only when the message has attachments; unchanged text does nothing; sets `editedAt`.
- `delete {id}`: own messages, or any message of a group the sender owns.
- `react {id, emoji}`: members only; toggles the sender's reaction; a new emoji beyond 20 distinct → error `Bu mesaja daha fazla farklı tepki eklenemez.`
- `pin {id, pinned}`: members, `text` messages only; when pinning, also posts a `pin` message.
- `pins {convoId}`, `typing {convoId}`: members only. `pins` answers with at most the 50 newest pinned messages (by message id). `typing` is forwarded at most once per 3 seconds per user and conversation; the others are dropped. Pinning (not unpinning) counts as sending: the same rate limit and, in a DM, the same friendship rule and error texts as `send`.
- `read {convoId, messageId}`: read position becomes the larger of the two; `convoUpdated` to the user's own connections.
- `friendRequest {name}`: by `sameName`. Answers `friendResult`: not found `Bu isimde bir kullanıcı bulunamadı.`; self `Kendine arkadaşlık isteği gönderemezsin.`; already friends `<name> zaten arkadaşın.`; already sent `<name> kullanıcısına zaten istek gönderdin.`; ok `<name> kullanıcısına arkadaşlık isteği gönderildi.`, or when the other had already asked, they become friends and ok `<name> ile artık arkadaşsınız!`. Both sides get `friendUpdate` (the receiver of a new request with `from: <name>`).
- `friendRespond {userId, accept}`: on a pending row; accept (only by the receiver) → friends, `friendUpdate` both sides (`accepted: <name>` to the requester); otherwise the row is deleted (decline or cancel) and both get relation null.
- `friendRemove {userId}`: deletes the row; both get relation null.
- `openDm {userId}`: an accepted friend of the sender only (anyone else, a pending row included, is ignored, so ids cannot be probed). Creates the DM if missing, hidden for the other user until its first message; un-hides it for the sender; `convoUpdated` with `open: true` to the sender only.
- `closeConvo {convoId}`: hides it for the sender; `convoUpdated` to the sender.
- `createGroup {userIds, name, forceGroup}`: only the sender's friends count, at most 9 of them. None → error `Grup için en az bir arkadaş seç.`. Exactly one and not `forceGroup` → behaves like `openDm`. Otherwise creates the group owned by the sender, posts system `created`, sends `convoUpdated` to every member (`open: true` to the creator).
- `groupAdd {convoId, userIds}`: members add their own friends up to 10 members; new members start with the read position at the last message; posts system `added` with the ids; `convoUpdated` to all members.
- `groupLeave {convoId}`: posts system `left`, removes the sender (`convoRemoved` to them), deletes the group when nobody is left, passes ownership to the earliest-joined remaining member when the owner left, `convoUpdated` to the rest.
- `groupRemove {convoId, userId}`: owner only, not themself; posts system `removed`, removes the member (`convoRemoved` to them), `convoUpdated` to the rest.
- `groupEdit {convoId, name, icon}`: any member; `name` cleaned to 40 (empty → null); `icon` an upload url, or null to remove; anything else keeps the old icon; nothing changes → nothing sent; a changed name posts system `renamed` with the new name; `convoUpdated` to all members.
- `setStatus {status?, customStatus?}`: `status` one of online, idle, dnd, invisible (otherwise unchanged); `customStatus` cleaned to 80 (absent: unchanged).
- `idle {idle}`: this connection's 10-minute inactivity flag (not stored). A user counts as idle when every live connection of theirs reported idle.
- `updateProfile {color?, avatar?, about?}`: `color` `#rrggbb` (else unchanged), `avatar` upload url or null (else unchanged), `about` cleaned to 190 (absent: unchanged).

### Calls (phase 2)

One account can join one room at a time. The connection that joins owns the media session.

- `callStart {convoId}` creates one room per conversation and joins the caller. The server sends `callRing {convoId, callId, callerId}` to eligible invitees and `callUpdated {convoId, call}` to conversation members.
- `callAccept {convoId, callId}` accepts a pending invitation and joins. `callReject {convoId, callId}` dismisses the invitation without joining. `callJoin {convoId, callId}` joins a running call. When a pending invitation is consumed by any of these actions, `callRingDismissed {convoId, callId}` goes to all connections of that user. `callLeave {convoId, callId}` leaves and releases that connection's media. Repeated actions must not duplicate participants or history entries.
- The server authenticates each operation on the existing WebSocket, verifies current conversation membership and DM friendship, and applies the shared action limit to user-initiated mutations. DM capacity is two and group capacity is ten. Stale call IDs never apply to a replacement room. Leaving or being removed from the conversation revokes call access.
- `Convo.call` is null or `{id, startedAt, callerId, participants}`. Each participant has `{userId, seat, muted, deafened, speaking, camera, screen}`. Seats start at zero and stay fixed until departure. `callMediaState {convoId, callId, muted?, deafened?, speaking?, camera?, screen?}` updates the sender’s state. Muting clears speaking. Deafening silences local playback independently of microphone capture.
- The media connection belongs to the authenticated WebSocket session. Media credentials and SDP are exchanged in frames, never URL parameters. Clients exchange SDP only with the SFU. SDP and ICE from a peer are never sent to another peer. The server advertises its own media endpoint and learns peer-reflexive candidates for clients with mDNS-only candidates.
- Every negotiation frame includes `convoId`, `callId` and `revision`. The joining client sends `callOffer` with `sdp`. The SFU returns `callAnswer` with `sdp`. Publishing MIDs 0, 1 and 2 carry microphone, camera and screen respectively.
- The client requests updates with `callSubscribe`. The server derives subscriptions from room membership and media state. It sends `callSubscriptionOffer` with `sdp` and `tracks`, each containing `{mid, userId, source}`. Sources are `microphone`, `camera` and `screen`. If `sdp` is null, only the track map needs updating and no answer is required. Otherwise the client returns `callSubscriptionAnswer` with `sdp`. The server reports `callSubscriptionReady` or `callSubscriptionFailed`. Match replies by room and revision.
- Receive MIDs start at 3 in triples ordered by seat, skipping the receiver’s seat. RTP sequence numbers continue across seat reuse. RTP header extensions are negotiated per connection. The SFU builds outgoing packets without copying the publisher’s raw extension IDs. UDP and passive ICE-TCP (RFC 4571) share a port number.
- The room has no persisted media state. Losing the authenticated connection releases its peer; a reconnecting member can join again if the room still exists. A restart clears rooms. When the last participant leaves, the server broadcasts `callUpdated` with null and posts one `call` history message using the existing `{ended, duration?}` JSON text shape (`duration` in seconds).
