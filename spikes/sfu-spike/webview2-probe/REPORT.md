# WebView2 probe: browser engines on the str0m SFU

Date 2026-11-29. Written by the controller from the probe agent's report, because the agent could not save files. Branch `muhabbet/calls-spike`. Nothing committed; `spikes/` is untracked.

## Result

Browser engines work end to end with the str0m SFU, but only after three fixes to the spike SFU (`spikes/sfu-spike/src/main.rs`).

- **WebView2** (runtime 158.0.4370.45; host built with wry 0.57 and tao 0.37.1, the same layer Tauri 2 uses): works.
- **Chrome** 158.0.8127.37 and **Edge** 158.0.4370.45, both headless: work.
- In every engine the publisher sent the fake microphone (Opus) and the fake camera (VP8), and the subscriber decoded and played them.
- Final 40 s runs: about 798 frames decoded, 0 lost, no freeze. First decoded frame 320–440 ms after the subscriber's offer.

## The three fixes to the SFU

1. **Keyframe relay.** A subscriber's keyframe request (PLI/FIR) is relayed to the publisher, throttled to once per 500 ms. Without it the late subscriber never decoded video (`framesDecoded=0`, `pliSent=92`).
2. **Sequence numbers with an offset.** Each subscriber slot uses `publisher_ext_seq + offset` instead of renumbering from 1. Without it a packet repaired by NACK/RTX got a wrong newer number, and video froze for about 3 s (`framesDropped` 1→61). Audio loss was hidden.
3. **Receive thread.** `--recv-thread` runs a blocking `recv_from` with no timeout on its own thread. The per-turn `set_read_timeout` path lost 41 of 1330 audio packets in 30 s; a 4 MB receive buffer did not help. With the thread: 0 missing. The old str0m demo shows the same loss (8 gaps in 8 s). The cause is probably Winsock `SO_RCVTIMEO`; that is not proven beyond this A/B test.

## Synthetic media (what is and is not real)

- Camera: Chromium's built-in fake device (`fake_device_0`), a generated animated pattern at 640x480, about 20 fps, VP8 via libvpx.
- Microphone: Chromium's built-in fake input (`Fake Default Audio Input`), 48 kHz, a generated repeating beep.
- Not real: a physical camera, a physical microphone, hardware encoders.

Flags: `--use-fake-device-for-media-stream --use-fake-ui-for-media-stream --autoplay-policy=no-user-gesture-required --allow-loopback-in-peer-connection`. The loopback flag is test-only, because everything ran on 127.0.0.1. Chrome and Edge also ran with `--headless=new` and their own profile folder.

## Evidence per criterion

**A. Publish: met.** getUserMedia returned both fake tracks in 145 ms (WebView2), 111 ms (Chrome) and 128 ms (Edge). The SFU logged `p1 connected`, `media added mid=0 Audio` and `mid=1 Video`, and about 50 audio and 60 video packets/s. WebView2 publisher video encoded and sent:

| Time | Bytes sent | Frames encoded |
|---|---|---|
| 1 s | 45,898 | 18 |
| 10 s | 541,496 | 198 |
| 20 s | 1,062,895 | 398 |
| 30 s | 1,604,014 | 598 |
| 40 s | 2,127,921 | 798 |

Audio rose from 2,288 to 119,489 bytes. Chrome and Edge rose the same way.

**B. Subscribe and decode: met (40 s).** `ontrack` fired for audio (mid 0) and video (mid 1). WebView2 subscriber:

| Time | Frames decoded | Audio bytes |
|---|---|---|
| 1 s | 18 | 2,887 |
| 10 s | 198 | 30,564 |
| 20 s | 398 | 60,494 |
| 30 s | 598 | 90,439 |
| 40 s | 798 | 120,263 |

- Video: 20 fps, 640x480, one keyframe, 0 lost.
- Audio: 1997 packets, 0 lost, jitter buffer about 57 ms, `concealedSamples` flat after start-up.
- Chrome decoded 797 frames and Edge 797. The SFU counted `missing_at_socket=0` in every final run.

**C. Candidates and IP exposure: met.**
- With the fake-UI flag, every engine offered real host candidates on 127.0.0.1 and 192.168.1.136 (UDP and TCP). No srflx or relay candidates, since no STUN or TURN was configured.
- Without the flag, WebView2 offered only mDNS `<uuid>.local` UDP candidates, also for the publisher, even after camera and microphone were allowed.
- Without the loopback flag, nothing reached the SFU and ICE failed after 15.4 s.
- With mDNS only, str0m learned the peer-reflexive address from the STUN source (`route learned s1 <- 127.0.0.1:49428`). The browser showed `local prflx`. There was no delay: offer to connected took 199–301 ms.
- The subscriber's answer contained only `0.0.0.0` and the server's own `127.0.0.1 38242`. No publisher port, LAN address or `.local` name appeared. The 127.0.0.1 match is the server itself, because everything ran on one machine.

**D. Timing: met.**

| | WebView2 | Chrome | Edge |
|---|---|---|---|
| getUserMedia | 116–294 ms | 111 ms | 128 ms |
| ICE gathering | about 135 ms | about 135 ms | about 160 ms |
| Publisher offer → connected | 277 ms (218–655) | 268 ms | 274 ms |
| Subscriber offer → connected | 222 ms | 309 ms | 274 ms |
| Subscriber offer → first decoded frame | 322 ms | 411 ms | 410 ms |
| getUserMedia → first decoded frame (both starting together) | 438 ms | 422 ms | not run |

**E. WebView2 permissions: met, with one product consequence.**
- With the flags in `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, no `PermissionRequested` event fired, and the flags alone were enough.
- Without the fake-UI flag, the event fired for microphone (kind 1) and camera (kind 2) on `http://127.0.0.1:8091/`.
  - Left at its default, getUserMedia stayed pending, which means WebView2's own prompt. The probe did not see that prompt on screen.
  - With the handler set to ALLOW, getUserMedia took 248 ms and the call ran fully.
- Autoplay of remote audio needed the autoplay flag.
- **Product consequence:** the real Muhabbet desktop app must handle `PermissionRequested` for its own origin, through a Tauri `with_webview` hook, behind Muhabbet's own consent UI. Otherwise camera and microphone calls hang.

## What changed in the spike

- `spikes/sfu-spike/src/main.rs`: the three fixes above, plus diagnostics (route learned, sequence GAP/LATE, raw-socket gap counts, an `--rcvbuf` switch). The demo still works: 3 of 3 clients, 4 of 4 tracks, 0 leaks.
- New: `webview2-probe/` with `bridge.cjs` (Node built-ins only, on 127.0.0.1:8091, since 8080 is used by another local program; it forwards `POST /offer` to the SFU's TCP port 127.0.0.1:38243), `web/` (publisher and subscriber pages), `wv2-host/` (a tao window and wry WebView per URL, with its own profile folder; it logs or answers permission requests), `run-probe.ps1`, and `summarize.cjs`.
- Logs are in `webview2-probe/out/` (git-ignored by `spikes/sfu-spike/.gitignore`).

## Seen but not changed

- The SFU answers the publisher's sendrecv m-lines with sendrecv; they should be recvonly.
- Header extensions are not forwarded, so video orientation is lost.
- The answer picks VP8 (96) with RTX (97) and Opus (111).

## Firewall

No prompts were seen in this run, and no firewall rules were created. Everything was bound to 127.0.0.1. The earlier rules for `target\debug\sfu-spike.exe` from the first spike are still present (see `REPORT.md` of the spike).

## Not proven yet

- A real camera and microphone, hardware codecs, and the permission prompt UI itself.
- A real network: a second machine, NAT, packet loss, STUN/TURN, the TCP fallback, and a server not on loopback.
- The actual Tauri application (its config, CSP, IPC and permission defaults). The host used wry and tao directly.
- More than one publisher with one subscriber, or runs longer than 60 s.
- Renegotiation, ICE restart, simulcast, bandwidth estimation, H.264, and NACK/RTX under real loss.

## Next steps for the detailed Phase 2 plan

1. SFU core: keyframe relay, sequence offsets, a dedicated receive thread (never a per-turn timeout), recvonly answers for publishers, and a decision on which header extensions to forward.
2. Expect mDNS-only offers from browsers. Rely on peer-reflexive learning and the source-address route table; never relay browser candidates.
3. Handle `PermissionRequested` for the app's own origin in the desktop app, through a Tauri `with_webview` hook, behind Muhabbet's own consent UI.
4. Real-network probe: a server on a second machine, a real camera in the Tauri app, 3–10 people, 10 minutes or more, with artificial packet loss.
5. Signalling: non-trickle SDP over the WebSocket, server-initiated renegotiation, and mapping tracks to users by mid/msid.
