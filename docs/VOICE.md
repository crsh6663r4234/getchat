# Calls (return in phase 2)

Muhabbet 6.0.0 phase 1 has no calls. The server ignores `call*` messages and sends `call: null` in every conversation; the app shows no call button, ringing or call screen. `GET /api/info` answers `iceServers: []`.

Calls are planned for phase 2 (see `docs/superpowers/specs/2026-11-25-muhabbet-replacement-design.md`): one-to-one and group voice, camera and screen sharing through a selective forwarding unit inside the server, so that people never learn each other's network address, with a WebSocket relay for audio and screen sharing where media cannot connect. Calls will not be end-to-end encrypted. The server settings `GHOSTCHAT_STUN_URLS`, `GHOSTCHAT_TURN_URLS` and `GHOSTCHAT_TURN_SHARED_SECRET` are kept for then and are not read yet; `GHOSTCHAT_LIVEKIT_*` are gone.

Until phase 2 is released, 6.0.0 is not published to `main`: today's users have calls in GhostChat 5.x, and the update must not take them away. This page and [PROTOCOL.md](PROTOCOL.md) will describe the call messages when they exist.
