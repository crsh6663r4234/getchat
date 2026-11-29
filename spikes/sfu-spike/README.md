# sfu-spike (throwaway)

Muhabbet Phase 2 spike: a str0m-based SFU that forwards audio and video RTP between WebRTC
connections over ONE UDP port. Not product code; it has its own `[workspace]` and its own
`Cargo.lock`, so it never touches the product workspace at the repo root.

Results and the library decision are in [REPORT.md](REPORT.md).

## Run the evidence

From `spikes/sfu-spike`:

```powershell
cargo build
# 2 publishers + 1 subscriber on loopback (default ports: media UDP 38242, signalling TCP 38243)
cargo run -- demo --ip 127.0.0.1 --secs 8
# same on the machine's LAN address (Windows may show a firewall prompt for the exe, see REPORT.md)
cargo run -- demo --ip 192.168.1.136 --secs 8
# a 10-person load point (10 publishers, 10 subscribers each receiving all 10)
cargo build --release
./target/release/sfu-spike.exe demo --ip 127.0.0.1 --secs 10 --pubs 10 --subs 10
```

`demo` starts the server and every client as **separate processes** of the same exe, waits,
and prints an `---- EVIDENCE ----` block: the server's thread count and CPU, the distinct ICE
candidates the server sent to all clients, and a check that no client's address appears in what
the server sent to any other client.

Individual modes, if you want to run the pieces by hand in separate terminals:

```powershell
cargo run -- server     --ip 127.0.0.1 [--udp-port 38242] [--sig-port 38243] [--secs 0]
cargo run -- publisher  --ip 127.0.0.1 --name p1 --secs 8
cargo run -- subscriber --ip 127.0.0.1 --name s1 --expect 2 --secs 8
```

## What each piece is

- **server**: one media thread drives every client's `str0m::Rtc` on one `UdpSocket`, in str0m
  RTP mode. Incoming RTP payloads are copied unchanged into each subscriber's send stream (new
  SSRC and sequence numbers, same codec, RTP timestamp and marker). A second thread accepts
  signalling (one TCP connection per client, one JSON line each way: offer in, answer out), a
  stand-in for the product WebSocket.
- **publisher**: str0m client that offers sendonly Opus audio + VP8 video and writes synthetic
  frames (50 audio frames/s, 30 video frames/s).
- **subscriber**: str0m client in RTP mode that offers `--expect` x (recvonly audio + recvonly
  video) and counts the RTP packets it gets per track and payload type.

`webrtc-rs-probe/` is a second, separate crate (its own workspace) used only to check whether
webrtc-rs 0.21.1 lets two PeerConnections share one UDP port: `cd webrtc-rs-probe; cargo run`.
