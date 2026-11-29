# Muhabbet Phase 2 spike: SFU library choice

Date 2026-11-29. Windows 11 Home 10.0.26300, rustc 1.99.0 (x86_64-pc-windows-msvc). Branch `muhabbet/calls-spike` (from c7ac6df). Everything is in `spikes/sfu-spike`. No product file, root `Cargo.toml` or root `Cargo.lock` was changed. Nothing committed.

## Decision: str0m 0.26.0

**Use `str0m` (0.26.0, MIT OR Apache-2.0).**
- It met all six criteria on the first working attempt. One server thread handled 3 connections (20 in the load run) on one UDP port (38242) and forwarded the audio and video RTP payloads unchanged.
- The single port works because str0m is sans-IO. The application owns the one socket and hands each packet to the right connection (`Rtc::accepts`).
- It needs no async runtime, so it runs beside the product's tokio 1.53 without tying the two versions together.
- webrtc-rs 0.21.1 opens a socket for each PeerConnection. A second connection asking for the same fixed port fails (measured below). Sharing one port there would mean writing a custom `Runtime` socket layer, or using its `rtc` sans-IO core directly. That is the str0m model with a younger API.

Versions verified on crates.io on 2026-11-29: `str0m 0.26.0` (MSRV 1.89), `webrtc 0.21.1`.

## What was built

**Binary:** `src/main.rs` has four modes: `server`, `publisher`, `subscriber`, `demo`. `demo` starts the server and each client as separate processes and prints the evidence.

**Server:**
- Runs str0m in **RTP mode**.
- Each `Event::RtpPacket` from a publisher is written with `StreamTx::write_rtp` to the matching send stream of each subscriber.
- Kept as received: the payload bytes (the shared `Arc<[u8]>`; nothing is unpacked or decoded), the RTP timestamp and the marker bit. The payload type is matched by codec.
- New for each outgoing stream: the SSRC and the sequence numbers.

**Signalling stand-in:** one TCP connection per client, one JSON line each way (`{role,name,sdp}` in, `{sdp}` out). The server always answers.

**Clients:** str0m in their own processes, sending synthetic media.
- Audio: Opus, PT 111, one packet every 20 ms. Each packet is 80 bytes: TOC byte `0xF8` plus filler. It is not real audio.
- Video: VP8, PT 96, 30 frames/s.
  - Every 60th frame is a 6000-byte frame with a keyframe header (`9d 01 2a`, 640x360).
  - The other frames are 1200–2400 bytes of pattern data.
  - str0m's packetizer splits them into about 66 RTP packets/s.
  - It is not decodable video.
- Not tested: microphone, camera or screen capture, real encoders and decoders, a browser or WebView2 client.

**Finding (DTLS routing):**
- str0m's `accepts()` returns false for a client's DTLS ClientHello that arrives before the server's ICE pair is ready. The str0m `chat` example drops such a packet, and DTLS then retransmits after about 1 s. Measured connect times were 750–1200 ms.
- Fix: route an unaccepted packet by the sender address its STUN already came from. Connects then took 9–20 ms.
- The product needs this source-address table.

## Evidence per criterion

The command for criteria 1–4 and 6 was `cargo run -- demo --ip 127.0.0.1 --secs 8`, run in `spikes/sfu-spike`.

**1. Several connections on one UDP port, forwarding without re-encoding: MET**
```
SERVER media UDP 127.0.0.1:38242
SERVER -> p1|p2|s1 candidate: ... udp 2130706175 127.0.0.1 38242 typ host
SERVER rate t=5s  p1/audio in=50/s fwd=50/s  p1/video in=72/s fwd=72/s  p2/audio in=50/s fwd=50/s  p2/video in=73/s fwd=73/s
SERVER TOTAL p1/audio in=397 forwarded=383 | p1/video in=544 forwarded=521
SERVER TOTAL p2/audio in=399 forwarded=387 | p2/video in=544 forwarded=525
```
- Three offers (two publishers and one subscriber) were accepted on the same port.
- "forwarded" is lower than "in" only because the subscriber joined about 0.3 s after the publishers.
- The server never decodes anything.

**2. The subscriber receives both tracks: MET**
```
s1 CONNECTED signalling_answer=47ms ice_dtls_connected=60ms ; FIRST_RTP after 72ms
s1 TOTAL mid=dDN pt=96 codec=Vp8 rtp_packets=521 payload_bytes=431321 avg_pps=65.1
s1 TOTAL mid=eI3 pt=111 codec=Opus rtp_packets=386 payload_bytes=30880
s1 TOTAL mid=hOk pt=111 codec=Opus rtp_packets=383
s1 TOTAL mid=yka pt=96 codec=Vp8 rtp_packets=525
```
- Four tracks arrived with payload types 111 and 96.
- The counts match the server's forwarded counts within 3 packets, which were still in flight when the run stopped.
- Every audio payload is still 80 bytes. The bytes themselves were not compared.

**3. Clients are a second instance of the same library with synthetic media: MET**
- Both client types are str0m `Rtc` instances in their own processes.
- `p1 TOTAL sent audio_frames=400 video_frames=240`

**4. Only the server's own address is advertised, and no client address leaks: MET**
- `distinct candidate addresses the server sent to ALL clients: ["127.0.0.1 38242 typ host"]`, `leaks found: 0`
- LAN run: `["192.168.1.136 38242 typ host"]`, 0 leaks.
- 10x10 run: 20 client addresses checked, 0 leaks.
- How it was checked: every client prints its own address and the full SDP answer it received. Each answer was searched for every other client's `ip:port`, `ip port` and bare port number.
- Forwarded RTP uses the server's own SSRCs and sequence numbers, with no header extensions and no CSRC.
- Limit: on one machine all clients have the same IP, so the check relies on port numbers.

**5. Windows, 127.0.0.1 and the LAN address: MET, on this one machine**
- Both demo runs connected 3 of 3 clients and delivered 4 of 4 tracks at the same rates.
- The Wi-Fi profile is **Public**. The firewall is on with `NotifyOnListen=True`.
- Binding to 127.0.0.1 does not prompt. The release exe ran only on loopback and has no rule.
- Binding the debug exe to 192.168.1.136 showed the Windows Security Alert. Someone at the desk answered it.
- Result: rules `UDP Query User{...}` and `TCP Query User{...}` for `target\debug\sfu-spike.exe`, both Inbound, Allow, Public.
- Same-machine traffic over the LAN address is not filtered, so this run would have worked even with "Cancel".
- For another machine on the LAN: inbound UDP 38242 needs "Allow" or an explicit rule. Each new exe path (for example a release or installed build) prompts again.
- Clients only send outbound UDP, which needs no prompt. The production server normally runs on Linux.

**6. Measured numbers: MET**

| | 2 publishers + 1 subscriber, debug | same, release | 10 publishers + 10 subscribers, release |
|---|---|---|---|
| Offer until answer | 47–112 ms | 7–33 ms | – |
| Offer until ICE+DTLS connected | 58–126 ms (9–20 ms after the answer) | 9–46 ms | 26–60 ms |
| Audio, per track | 50 packets/s in and forwarded | same | 50/s in, 500/s out |
| Video, per track | 66–73 packets/s | same | 65–68/s in, 650–680/s out |
| Server total out | about 240 packets/s | – | about 11,700 packets/s (200 tracks) |
| Server threads (OS count) | 5 | 5 | 5 |
| Server CPU | 7.1% of one core (loopback), 14.8% (LAN) | 5.6% | 25.5% of one core |

- The spike creates 2 threads: the media loop on the main thread, and the signalling acceptor. The other 3 threads are Windows' own, and the count stayed 5 from 3 clients to 20.
- No tasks or threads are added per connection.
- CPU was measured with all clients on the same machine, so it is a rough upper bound.

## webrtc-rs comparison

- webrtc 0.21.1 is an async layer over the `rtc` sans-IO crate. In its `bind_transports`, each PeerConnection driver calls `std::net::UdpSocket::bind` for its own socket.
- Probe `spikes/sfu-spike/webrtc-rs-probe` (`cargo run`) built two connections, both asking for `with_udp_addrs(["127.0.0.1:38250"])`:
  - `pc1 build on 127.0.0.1:38250: Ok`
  - `pc2 build on 127.0.0.1:38250: Err(no udp_sockets or tcp_listeners available)`
- Dependencies: 111 crates for the str0m spike, 174 for the minimal webrtc-rs probe. webrtc-rs also pulls tokio 1.54.1 (it asks for at least 1.52.3), which would move the product's lockfile.
- A full webrtc-rs SFU was not built: str0m passed, and the single-port gap decides the choice. If the single port were ever dropped as a requirement, webrtc-rs would need its own fair attempt.

## What is NOT proven yet

- **Real codecs:** real encoders and decoders, PLI/FIR keyframe relaying, NACK/RTX, simulcast, bandwidth estimation and layer choice.
- **Real capture:** microphone, camera and screen.
- **Browser clients:** the product client is Tauri 2, so calls run in WebView2 (Chromium). This is the biggest open risk.
- **NAT across the internet:** only host candidates on one machine were tested. Advertising a public address and a second LAN machine were not tested.
- **ICE over TCP:** str0m has `Protocol::Tcp` and `TcpType`, but the application has to accept the TCP connections and add the RFC 4571 framing. Not built.
- **`GHOSTCHAT_MEDIA_UDP_PORT`:** the spike only has `--udp-port`. Binding 0.0.0.0, advertising the public address and IPv6 are not done.
- **Renegotiation:** the subscriber offered a fixed set of m-lines at the start. Server-initiated offers for joining or leaving a running call are not built. Each publisher's audio and video are not grouped by msid.
- **Disconnects, ICE restart and long runs:** each run lasted only 8–10 s.

## Risks of choosing str0m

- **Licence:** MIT OR Apache-2.0. No issue.
- **Maintenance:** one main maintainer, active. It is still 0.x, so pin `=0.26.x` and plan upgrade work.
- **Crypto and size:** `features=["rust-crypto"]` still pulls `aws-lc-rs`/`aws-lc-sys` (C code) through `dimpl` and `rcgen`. It built here on MSVC without cmake or NASM (about 2 min clean release build). It adds a C toolchain to the Linux server build, and the product has no aws-lc today. The spike's release exe is 6.1 MB.
- **MSRV:** 1.89. The product sets no `rust-version`; the toolchain here is 1.99.
- **Async runtime:** none needed. Run the media loop on its own thread (or `spawn_blocking`) with channels to Axum and tokio. There is no tokio version coupling.
- **Sans-IO cost:** the product has to build the source-address table, timers, TCP framing, keyframe relaying and per-subscriber layer choice itself. The spike's core is about 250 lines; production quality will be several times that.
- **Scaling:** one loop handled 11,700 packets/s at about 25% of a core. That is enough for one room of 10. Many rooms at once need sharding across several loops.

## What the detailed Phase 2 plan must decide next

1. **Signalling messages in `docs/PROTOCOL.md`** (the `call*` events):
   - call start, ring, accept, decline and leave;
   - `callOffer`/`callAnswer` in both directions, including server-initiated offers when someone joins, leaves or starts screen share;
   - mapping each track (mid/msid) to a user and a source: microphone, camera or screen;
   - mute, deafen and the speaking indicator;
   - whether trickle ICE is needed (probably not, since the server has one fixed candidate).
2. **Room model:** one `Rtc` per participant per call. Decide which tracks each subscriber receives (all, or for example only the active speaker's camera) and what happens to a call when the server restarts.
3. **Limit of 10:** enforce it when someone joins. At 10 people, each client receives up to 9 audio, 9 camera and 1 screen track, so decide bitrate caps and whether simulcast is needed.
4. **UDP-blocked fallback:** ICE over TCP (str0m can do it; the framing has to be built), the WebSocket relay (audio and screen only), or both. Decide the order and the timeout that triggers the fallback.
5. **Deployment:**
   - an env setting for the public address the server advertises;
   - firewall and port-forward steps in the self-host guide;
   - the firewall prompt when the server runs on Windows.
6. **First Phase 2 task:** repeat this spike with WebView2 as the client, using real `getUserMedia` and Opus/VP8, before building the room logic on top.
