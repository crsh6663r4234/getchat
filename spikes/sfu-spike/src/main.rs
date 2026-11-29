//! Muhabbet Phase 2 SFU spike (throwaway).
//!
//! One binary, four modes:
//!   sfu-spike server     --ip <ip> [--udp-port 38242] [--sig-port 38243] [--secs N]
//!   sfu-spike publisher  --ip <server-ip> --name p1 [--secs N]
//!   sfu-spike subscriber --ip <server-ip> --name s1 --expect 2 [--secs N]
//!   sfu-spike demo       --ip <ip> [--secs N]   (spawns server + 2 publishers + 1 subscriber
//!                                               as separate processes and checks the evidence)
//!
//! The server is a str0m SFU: ONE thread drives every client's `Rtc` on ONE UDP socket. It runs
//! in str0m "RTP mode", so incoming RTP packets are not depacketized; their payload bytes are
//! copied unchanged into a new RTP packet on each subscriber's send stream (new SSRC, new
//! sequence numbers, same payload type codec, same RTP timestamp, same marker bit).
//!
//! Signalling is a stand-in for the product WebSocket: one TCP connection per client,
//! one JSON line each way: {"role","name","sdp"} -> {"sdp"}.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpOffer};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::rtp::{RtpWrite, SeqNo};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};

// ---------------------------------------------------------------- args

struct Args(Vec<String>);
impl Args {
    fn get(&self, k: &str) -> Option<String> {
        self.0.iter().position(|a| a == k).and_then(|i| self.0.get(i + 1).cloned())
    }
    fn ip(&self) -> IpAddr {
        self.get("--ip").unwrap_or("127.0.0.1".into()).parse().expect("--ip")
    }
    fn num(&self, k: &str, d: u64) -> u64 {
        self.get(k).map(|v| v.parse().expect(k)).unwrap_or(d)
    }
}

fn config() -> RtcConfig {
    // Same small codec set everywhere: Opus audio, VP8 video. No RED, no RTX surprises.
    Rtc::builder().clear_codecs().enable_opus(true, false).enable_vp8(true)
}

fn main() {
    str0m::crypto::from_feature_flags().install_process_default();
    let argv: Vec<String> = std::env::args().collect();
    let mode = argv.get(1).cloned().unwrap_or_default();
    let args = Args(argv);
    match mode.as_str() {
        "server" => server(&args),
        "publisher" => client(&args, true),
        "subscriber" => client(&args, false),
        "demo" => demo(&args),
        _ => {
            eprintln!("usage: sfu-spike server|publisher|subscriber|demo --ip <ip> [...]");
            std::process::exit(2);
        }
    }
}

// ---------------------------------------------------------------- server

struct Joined {
    name: String,
    publisher: bool,
    rtc: Rtc,
}

struct Client {
    name: String,
    publisher: bool,
    rtc: Rtc,
    connected_logged: bool,
    /// For subscribers: server-side SendOnly m-lines, and which (publisher, mid) each carries.
    out_slots: Vec<OutSlot>,
}

struct OutSlot {
    mid: Mid,
    kind: MediaKind,
    source: Option<(usize, Mid)>,
    /// out seq = publisher's (extended) seq + offset. Keeps the publisher's gaps and order, so a
    /// packet the server lost and got back late through NACK/RTX lands in its right place, and the
    /// subscriber sees real losses (it can NACK/conceal) instead of a silently corrupt frame.
    seq_offset: Option<i64>,
}

struct Fwd {
    from: usize,
    mid: Mid,
    codec: Codec,
    time: u32,
    marker: bool,
    wallclock: Instant,
    payload: std::sync::Arc<[u8]>,
    /// Publisher's extended sequence number.
    seq: u64,
}

fn server(args: &Args) {
    let ip = args.ip();
    let udp_port = args.num("--udp-port", 38242) as u16;
    let sig_port = args.num("--sig-port", 38243) as u16;
    let secs = args.num("--secs", 0);

    let socket = UdpSocket::bind(SocketAddr::new(ip, udp_port)).expect("bind media UDP");
    let media_addr = socket.local_addr().unwrap();
    #[cfg(windows)]
    {
        let before = rcvbuf::get(&socket);
        let want = args.num("--rcvbuf", 0) as i32;
        if want > 0 {
            rcvbuf::set(&socket, want);
        }
        println!("SERVER SO_RCVBUF default={before} now={}", rcvbuf::get(&socket));
    }
    let listener = TcpListener::bind(SocketAddr::new(ip, sig_port)).expect("bind signalling TCP");
    println!("SERVER media UDP {media_addr}  signalling TCP {}", listener.local_addr().unwrap());
    println!("SERVER pid {}", std::process::id());

    // Thread 2: signalling acceptor. Builds the Rtc, answers the offer, hands Rtc to media loop.
    let (tx, rx) = mpsc::channel::<Joined>();
    std::thread::Builder::new()
        .name("signalling".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                if let Err(e) = handle_signalling(stream, media_addr, &tx) {
                    println!("SERVER signalling error: {e}");
                }
            }
        })
        .unwrap();
    println!("READY");

    // Thread 1 (main): the media loop for ALL clients.
    media_loop(socket, rx, secs, args.0.iter().any(|a| a == "--recv-thread"));
}

/// `--rcvbuf <bytes>`: the media socket's receive buffer (Winsock SO_RCVBUF). std has no setter;
/// ws2_32 is already linked by std. Probe finding: audio packets were lost on loopback with the default.
#[cfg(windows)]
mod rcvbuf {
    use std::net::UdpSocket;
    use std::os::windows::io::AsRawSocket;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_RCVBUF: i32 = 0x1002;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> i32;
        fn getsockopt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> i32;
    }
    pub fn set(s: &UdpSocket, bytes: i32) {
        let r = unsafe { setsockopt(s.as_raw_socket() as usize, SOL_SOCKET, SO_RCVBUF, (&bytes as *const i32).cast(), 4) };
        assert_eq!(r, 0, "setsockopt SO_RCVBUF");
    }
    pub fn get(s: &UdpSocket) -> i32 {
        let (mut v, mut len) = (0i32, 4i32);
        unsafe { getsockopt(s.as_raw_socket() as usize, SOL_SOCKET, SO_RCVBUF, (&mut v as *mut i32).cast(), &mut len) };
        v
    }
}

fn handle_signalling(
    stream: TcpStream,
    media_addr: SocketAddr,
    tx: &mpsc::Sender<Joined>,
) -> Result<(), String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let msg: serde_json::Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    let role = msg["role"].as_str().unwrap_or("").to_string();
    let name = msg["name"].as_str().unwrap_or("?").to_string();
    let offer = SdpOffer::from_sdp_string(msg["sdp"].as_str().unwrap_or(""))
        .map_err(|e| e.to_string())?;

    let mut rtc = config().set_rtp_mode(true).build(Instant::now());
    // The ONLY candidate the server ever advertises: its own media socket.
    let cand = Candidate::host(media_addr, "udp").map_err(|e| e.to_string())?;
    rtc.add_local_candidate(cand);
    let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| e.to_string())?;
    let sdp = answer.to_sdp_string();
    for l in sdp.lines().filter(|l| l.starts_with("a=candidate")) {
        println!("SERVER -> {name} candidate: {l}");
    }
    tx.send(Joined { name, publisher: role == "publisher", rtc }).map_err(|e| e.to_string())?;
    let mut w = stream;
    let reply = serde_json::json!({ "sdp": sdp }).to_string();
    writeln!(w, "{reply}").map_err(|e| e.to_string())?;
    Ok(())
}

fn media_loop(socket: UdpSocket, rx: Receiver<Joined>, secs: u64, recv_thread: bool) {
    // `--recv-thread`: a dedicated thread does blocking recv_from WITHOUT a timeout and hands the
    // datagrams over a channel. Probe finding: with SO_RCVTIMEO set on every loop turn (the default
    // path below) about 3% of the browser's audio packets never came off the socket on Windows.
    let recv_rx = recv_thread.then(|| {
        let s = socket.try_clone().unwrap();
        let (tx, r) = mpsc::channel::<(Vec<u8>, SocketAddr)>();
        std::thread::Builder::new()
            .name("udp-recv".into())
            .spawn(move || {
                let mut b = vec![0u8; 2000];
                loop {
                    match s.recv_from(&mut b) {
                        Ok((n, src)) => {
                            if tx.send((b[..n].to_vec(), src)).is_err() {
                                break;
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                        Err(e) => panic!("udp recv thread: {e:?}"),
                    }
                }
            })
            .unwrap();
        println!("SERVER udp receive thread on");
        r
    });
    let start = Instant::now();
    let mut clients: Vec<Client> = vec![];
    let mut buf = vec![0u8; 2000];
    // per (publisher name, kind): (in packets, forwarded packets) in the current second / total
    let mut sec_in: HashMap<String, (u64, u64)> = HashMap::new();
    let mut tot: HashMap<String, (u64, u64)> = HashMap::new();
    let mut last_report = Instant::now();
    let local = socket.local_addr().unwrap();
    let mut routes: HashMap<SocketAddr, usize> = HashMap::new();
    let mut kf_last: HashMap<(usize, Mid), Instant> = HashMap::new();
    let mut in_seq: HashMap<(usize, Mid), u64> = HashMap::new();
    let mut padding: HashMap<String, u64> = HashMap::new();
    // ssrc -> (last seq, missing at socket, datagrams)
    let mut raw_seq: HashMap<u32, (u16, u64, u64)> = HashMap::new();

    loop {
        if secs > 0 && start.elapsed() > Duration::from_secs(secs) {
            break;
        }
        loop {
            match rx.try_recv() {
                Ok(j) => {
                    println!("SERVER client joined: {} ({})", j.name, if j.publisher { "publisher" } else { "subscriber" });
                    clients.push(Client {
                        name: j.name,
                        publisher: j.publisher,
                        rtc: j.rtc,
                        connected_logged: false,
                        out_slots: vec![],
                    });
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        // Poll every client until it times out; collect packets to forward.
        let mut timeout = Instant::now() + Duration::from_millis(100);
        let mut fwd: Vec<Fwd> = vec![];
        let mut kf: Vec<(usize, Mid, KeyframeRequestKind, String)> = vec![];
        for (idx, c) in clients.iter_mut().enumerate() {
            if !c.rtc.is_alive() {
                continue;
            }
            loop {
                match c.rtc.poll_output() {
                    Ok(Output::Timeout(t)) => {
                        timeout = timeout.min(t);
                        break;
                    }
                    Ok(Output::Transmit(t)) => {
                        let _ = socket.send_to(&t.contents, t.destination);
                    }
                    Ok(Output::Event(e)) => match e {
                        Event::Connected => {
                            if !c.connected_logged {
                                c.connected_logged = true;
                                println!("SERVER {} connected (ICE+DTLS) t={}ms", c.name, start.elapsed().as_millis());
                            }
                        }
                        Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                            c.rtc.disconnect();
                        }
                        Event::MediaAdded(m) => {
                            println!("SERVER {} media added mid={} kind={:?} server-dir={:?}", c.name, m.mid, m.kind, m.direction);
                            if !c.publisher && m.direction == Direction::SendOnly {
                                c.out_slots.push(OutSlot { mid: m.mid, kind: m.kind, source: None, seq_offset: None });
                            }
                        }
                        Event::KeyframeRequest(req) => {
                            // A subscriber's decoder asks for a keyframe (PLI/FIR) on one of its
                            // server-side send streams: pass it on to the publisher stream it carries.
                            // Without this a browser that joins after the publisher's first keyframe
                            // never decodes video (probe: pliSent=92, framesDecoded=0).
                            if let Some((from, from_mid)) = c.out_slots.iter().find(|o| o.mid == req.mid).and_then(|o| o.source) {
                                kf.push((from, from_mid, req.kind, c.name.clone()));
                            }
                        }
                        Event::RtpPacket(p) => {
                            if !c.publisher {
                                continue;
                            }
                            let pt: Pt = p.header.payload_type;
                            let Some(params) = c.rtc.codec_config().find(|x| x.pt() == pt) else { continue };
                            let codec = params.spec().codec;
                            let Some(mid) = c.rtc.direct_api().stream_rx(&p.header.ssrc).map(|s| s.mid()) else { continue };
                            // Diagnostics: sequence gaps / late (repaired or reordered) packets per publisher stream.
                            let s = *p.seq_no;
                            if let Some(last) = in_seq.insert((idx, mid), s) {
                                if s > last + 1 {
                                    println!("SERVER seq GAP {} mid={mid} missing {} (last {last} now {s}) t={}ms", c.name, s - last - 1, start.elapsed().as_millis());
                                } else if s <= last {
                                    in_seq.insert((idx, mid), last);
                                    println!("SERVER seq LATE {} mid={mid} seq {s} after {last} payload={}B t={}ms", c.name, p.payload.len(), start.elapsed().as_millis());
                                }
                            }
                            if p.payload.is_empty() {
                                *padding.entry(c.name.clone()).or_default() += 1;
                            }
                            fwd.push(Fwd {
                                from: idx,
                                mid,
                                codec,
                                time: p.header.timestamp,
                                marker: p.header.marker,
                                wallclock: p.timestamp,
                                payload: p.payload.clone(),
                                seq: s,
                            });
                        }
                        _ => {}
                    },
                    Err(e) => {
                        println!("SERVER {} error {e:?}", c.name);
                        c.rtc.disconnect();
                        break;
                    }
                }
            }
        }

        // Relay keyframe requests to the publisher, at most one per publisher stream per 500 ms.
        for (from, from_mid, kind, who) in kf {
            let key = (from, from_mid);
            if kf_last.get(&key).is_some_and(|t: &Instant| t.elapsed() < Duration::from_millis(500)) {
                continue;
            }
            kf_last.insert(key, Instant::now());
            let p = &mut clients[from];
            if let Some(rx) = p.rtc.direct_api().stream_rx_by_mid(from_mid, None) {
                rx.request_keyframe(kind);
                println!("SERVER keyframe request {kind:?} from {who} -> {} mid={from_mid} t={}ms", p.name, start.elapsed().as_millis());
            }
        }

        // Forward: copy payload bytes into each subscriber's matching send stream (no re-encode).
        for f in fwd {
            let from_name = clients[f.from].name.clone();
            let kind = if f.codec.is_audio() { "audio" } else { "video" };
            let key = format!("{from_name}/{kind}");
            sec_in.entry(key.clone()).or_default().0 += 1;
            tot.entry(key.clone()).or_default().0 += 1;
            for (sidx, s) in clients.iter_mut().enumerate() {
                if sidx == f.from || s.publisher || !s.rtc.is_alive() {
                    continue;
                }
                let want = if f.codec.is_audio() { MediaKind::Audio } else { MediaKind::Video };
                let slot_i = match s.out_slots.iter().position(|o| o.source == Some((f.from, f.mid))) {
                    Some(i) => i,
                    None => match s.out_slots.iter().position(|o| o.source.is_none() && o.kind == want) {
                        Some(i) => {
                            s.out_slots[i].source = Some((f.from, f.mid));
                            println!("SERVER map {from_name} mid={} {kind} -> {} out mid={}", f.mid, s.name, s.out_slots[i].mid);
                            i
                        }
                        None => continue,
                    },
                };
                let Some(out_pt) = s.rtc.codec_config().find(|x| x.spec().codec == f.codec).map(|x| x.pt()) else { continue };
                let out_mid = s.out_slots[slot_i].mid;
                // First packet on this slot is sent as seq 1000; later ones keep the publisher's spacing.
                let off = *s.out_slots[slot_i].seq_offset.get_or_insert(1000 - f.seq as i64);
                let seq = (f.seq as i64 + off) as u64;
                let mut api = s.rtc.direct_api();
                let Some(tx) = api.stream_tx_by_mid(out_mid, None) else { continue };
                tx.write_rtp(
                    RtpWrite::new(out_pt, SeqNo::from(seq), f.time, f.wallclock, f.payload.clone())
                        .marker(f.marker),
                );
                sec_in.entry(key.clone()).or_default().1 += 1;
                tot.entry(key.clone()).or_default().1 += 1;
            }
        }

        if last_report.elapsed() >= Duration::from_secs(1) {
            last_report = Instant::now();
            let mut keys: Vec<_> = sec_in.keys().cloned().collect();
            keys.sort();
            let line: Vec<String> = keys
                .iter()
                .map(|k| { let (i, o) = sec_in[k]; format!("{k} in={i}/s fwd={o}/s") })
                .collect();
            if !line.is_empty() {
                let pad = if padding.is_empty() { String::new() } else { format!("  empty-payload(total)={padding:?}") };
                println!("SERVER rate t={}s  {}{pad}", start.elapsed().as_secs(), line.join("  "));
                if start.elapsed().as_secs() % 10 == 0 {
                    let mut v: Vec<_> = raw_seq.iter().filter(|(_, x)| x.2 > 50).map(|(s, x)| format!("ssrc {s}: datagrams={} missing_at_socket={}", x.2, x.1)).collect();
                    v.sort();
                    println!("SERVER raw-socket RTP {}", v.join(" | "));
                }
            }
            sec_in.clear();
        }

        // Read one datagram (or time out), route it to the Rtc that accepts it.
        let wait = timeout.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        let got = if let Some(r) = &recv_rx {
            match r.recv_timeout(wait) {
                Ok((data, src)) => {
                    buf[..data.len()].copy_from_slice(&data);
                    Ok((data.len(), src))
                }
                Err(_) => Err(std::io::Error::from(ErrorKind::TimedOut)),
            }
        } else {
            socket.set_read_timeout(Some(wait)).unwrap();
            socket.recv_from(&mut buf)
        };
        match got {
            Ok((n, source)) => {
                // Diagnostics: SRTP keeps the RTP header in clear, so count seq gaps per SSRC as the
                // packets come off the socket (before str0m), to tell network loss from in-process loss.
                if n >= 12 && (128..=191).contains(&buf[0]) && !(192..=223).contains(&buf[1]) {
                    let ssrc = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);
                    let seq = u16::from_be_bytes([buf[2], buf[3]]);
                    let e = raw_seq.entry(ssrc).or_insert((seq.wrapping_sub(1), 0, 0));
                    let d = seq.wrapping_sub(e.0);
                    if d > 1 && d < 1000 {
                        e.1 += (d - 1) as u64;
                    }
                    if d >= 1 && d < 1000 {
                        e.0 = seq;
                    }
                    e.2 += 1;
                }
                if let Ok(contents) = buf[..n].try_into() {
                    let input = Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents });
                    // A client's first STUN can arrive before this loop picked up its Rtc: drain again.
                    if !clients.iter().any(|c| c.rtc.accepts(&input)) {
                        while let Ok(j) = rx.try_recv() {
                            println!("SERVER client joined: {} ({})", j.name, if j.publisher { "publisher" } else { "subscriber" });
                            clients.push(Client { name: j.name, publisher: j.publisher, rtc: j.rtc, connected_logged: false, out_slots: vec![] });
                        }
                    }
                    // Route by str0m's accepts(); if it says no (DTLS ClientHello that arrives before
                    // the server-side ICE pair is viable), fall back to the source address that this
                    // client's STUN already came from. Without this the hello is dropped and DTLS
                    // waits ~1 s for a retransmit.
                    let idx = clients.iter().position(|c| c.rtc.accepts(&input)).or_else(|| routes.get(&source).copied());
                    if let Some(i) = idx {
                        if routes.insert(source, i).is_none() {
                            // Peer-reflexive learning: the first datagram (a STUN binding request)
                            // tells the server where this client really is.
                            println!("SERVER route learned: {} <- {source} (first byte {}) t={}ms", clients[i].name, buf[0], start.elapsed().as_millis());
                        }
                        let c = &mut clients[i];
                        if let Err(e) = c.rtc.handle_input(input) {
                            println!("SERVER {} input error {e:?}", c.name);
                            c.rtc.disconnect();
                        }
                    } else {
                        println!("SERVER DROPPED unrouted datagram from {source} ({n} bytes, first byte {}) t={}ms", buf[0], start.elapsed().as_millis());
                    }
                } else {
                    println!("SERVER DROPPED unparseable datagram from {source} ({n} bytes)");
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            // Windows reports ICMP port-unreachable from a vanished peer as ConnectionReset.
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Err(e) => panic!("udp recv: {e:?}"),
        }
        let now = Instant::now();
        for c in clients.iter_mut().filter(|c| c.rtc.is_alive()) {
            let _ = c.rtc.handle_input(Input::Timeout(now));
        }
    }

    let mut keys: Vec<_> = tot.keys().cloned().collect();
    keys.sort();
    for k in keys {
        let (i, o) = tot[&k];
        println!("SERVER TOTAL {k} in={i} forwarded={o}");
    }
}

// ---------------------------------------------------------------- clients

fn client(args: &Args, publisher: bool) {
    let server_ip = args.ip();
    let sig_port = args.num("--sig-port", 38243) as u16;
    let name = args.get("--name").unwrap_or(if publisher { "p".into() } else { "s".into() });
    let secs = args.num("--secs", 8);
    let expect = args.num("--expect", 2) as usize;

    // Client binds on the same interface it uses to reach the server.
    let socket = UdpSocket::bind(SocketAddr::new(server_ip, 0)).expect("bind client UDP");
    let local = socket.local_addr().unwrap();
    println!("{name} LOCAL_ADDR {local}");

    let mut rtc = if publisher { config().build(Instant::now()) } else { config().set_rtp_mode(true).build(Instant::now()) };
    rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
    let mut api = rtc.sdp_api();
    let mut mids = vec![];
    if publisher {
        mids.push(api.add_media(MediaKind::Audio, Direction::SendOnly, Some(name.clone()), None, None));
        mids.push(api.add_media(MediaKind::Video, Direction::SendOnly, Some(name.clone()), None, None));
    } else {
        for _ in 0..expect {
            mids.push(api.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None));
            mids.push(api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None));
        }
    }
    let (offer, pending) = api.apply().expect("offer");

    let t0 = Instant::now();
    let mut stream = TcpStream::connect(SocketAddr::new(server_ip, sig_port)).expect("connect signalling");
    let req = serde_json::json!({
        "role": if publisher { "publisher" } else { "subscriber" },
        "name": name,
        "sdp": offer.to_sdp_string(),
    });
    writeln!(stream, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
    let answer_sdp = reply["sdp"].as_str().unwrap().to_string();
    let t_answer = t0.elapsed();
    for l in answer_sdp.lines().filter(|l| l.starts_with("a=candidate")) {
        println!("{name} RECEIVED candidate: {l}");
    }
    {
        // Dump every address-looking token the server sent us, for the leak check in `demo`.
        let addrs: Vec<&str> = answer_sdp
            .lines()
            .filter(|l| l.starts_with("a=candidate") || l.starts_with("c=") || l.starts_with("m="))
            .collect();
        println!("{name} ANSWER_ADDR_LINES {}", addrs.join(" | "));
        println!("{name} ANSWER_SDP_BEGIN");
        print!("{answer_sdp}");
        println!("{name} ANSWER_SDP_END");
    }
    let answer = SdpAnswer::from_sdp_string(&answer_sdp).expect("answer");
    rtc.sdp_api().accept_answer(pending, answer).expect("accept answer");

    let mut buf = vec![0u8; 2000];
    let mut connected_at: Option<Instant> = None;
    let mut first_media: Option<Duration> = None;
    // publisher media clock
    let (audio_pt, video_pt) = if publisher {
        let a = rtc.codec_config().find(|p| p.spec().codec == Codec::Opus).unwrap().pt();
        let v = rtc.codec_config().find(|p| p.spec().codec == Codec::Vp8).unwrap().pt();
        (a, v)
    } else {
        (0.into(), 0.into())
    };
    let mut next_audio = Instant::now();
    let mut next_video = Instant::now();
    let (mut a_ticks, mut v_ticks, mut v_frame) = (0u64, 0u64, 0u64);
    let (mut a_sent, mut v_sent) = (0u64, 0u64);
    // subscriber counters: per mid -> (pt, packets, bytes), per-second
    let mut recv: HashMap<Mid, (u8, u64, u64)> = HashMap::new();
    let mut recv_sec: HashMap<Mid, u64> = HashMap::new();
    let mut last_report = Instant::now();
    let mut counting_since: Option<Instant> = None;

    loop {
        if let Some(c) = connected_at {
            if c.elapsed() > Duration::from_secs(secs) {
                break;
            }
        } else if t0.elapsed() > Duration::from_secs(20) {
            println!("{name} FAILED to connect within 20s");
            std::process::exit(1);
        }

        // Publisher: synthetic media.
        if publisher && connected_at.is_some() {
            let now = Instant::now();
            if now >= next_audio {
                // Synthetic Opus: TOC 0xF8 (CELT FB, 20 ms, mono, 1 frame) + 79 filler bytes.
                let mut f = vec![0xF8u8];
                f.extend((0..79).map(|i| (i as u8).wrapping_mul(31).wrapping_add(a_ticks as u8)));
                if let Some(w) = rtc.writer(mids[0]) {
                    w.write(audio_pt, now, MediaTime::new(a_ticks, Frequency::FORTY_EIGHT_KHZ), f).unwrap();
                    a_sent += 1;
                }
                a_ticks += 960;
                next_audio += Duration::from_millis(20);
            }
            if now >= next_video {
                // Synthetic VP8: 30 fps; keyframe header every 60 frames (bit0 of byte0 = 0,
                // start code 9d 01 2a, 640x360); 1.2-6 KB per frame, so frames span several RTP packets.
                let key = v_frame % 60 == 0;
                let size = if key { 6000 } else { 1200 + (v_frame as usize % 5) * 300 };
                let mut f = vec![0u8; size];
                if key {
                    f[0] = 0x10;
                    f[3..6].copy_from_slice(&[0x9d, 0x01, 0x2a]);
                    f[6..8].copy_from_slice(&640u16.to_le_bytes());
                    f[8..10].copy_from_slice(&360u16.to_le_bytes());
                } else {
                    f[0] = 0x11;
                }
                for (i, b) in f.iter_mut().enumerate().skip(10) {
                    *b = (i as u8) ^ (v_frame as u8);
                }
                if let Some(w) = rtc.writer(mids[1]) {
                    w.write(video_pt, now, MediaTime::new(v_ticks, Frequency::NINETY_KHZ), f).unwrap();
                    v_sent += 1;
                }
                v_ticks += 3000;
                v_frame += 1;
                next_video += Duration::from_micros(33_333);
            }
        }

        let timeout;
        loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    timeout = t;
                    break;
                }
                Ok(Output::Transmit(t)) => {
                    let _ = socket.send_to(&t.contents, t.destination);
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => {
                        let d = t0.elapsed();
                        connected_at = Some(Instant::now());
                        next_audio = Instant::now();
                        next_video = Instant::now();
                        println!("{name} CONNECTED signalling_answer={}ms ice_dtls_connected={}ms", t_answer.as_millis(), d.as_millis());
                    }
                    Event::RtpPacket(p) => {
                        if first_media.is_none() {
                            first_media = Some(t0.elapsed());
                            counting_since = Some(Instant::now());
                            println!("{name} FIRST_RTP after {}ms", t0.elapsed().as_millis());
                        }
                        let mid = rtc.direct_api().stream_rx(&p.header.ssrc).map(|s| s.mid());
                        if let Some(mid) = mid {
                            let e = recv.entry(mid).or_insert((*p.header.payload_type, 0, 0));
                            e.1 += 1;
                            e.2 += p.payload.len() as u64;
                            *recv_sec.entry(mid).or_default() += 1;
                        }
                    }
                    _ => {}
                },
                Err(e) => {
                    println!("{name} rtc error {e:?}");
                    std::process::exit(1);
                }
            }
        }

        if !publisher && last_report.elapsed() >= Duration::from_secs(1) {
            last_report = Instant::now();
            let mut ks: Vec<_> = recv_sec.keys().cloned().collect();
            ks.sort_by_key(|m| m.to_string());
            let s: Vec<String> = ks.iter().map(|m| format!("mid={m} {}/s", recv_sec[m])).collect();
            if !s.is_empty() {
                println!("{name} rate {}", s.join("  "));
            }
            recv_sec.clear();
        }

        let mut wake = timeout;
        if publisher && connected_at.is_some() {
            wake = wake.min(next_audio).min(next_video);
        }
        let wait = wake.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        socket.set_read_timeout(Some(wait)).unwrap();
        match socket.recv_from(&mut buf) {
            Ok((n, source)) => {
                if let Ok(contents) = buf[..n].try_into() {
                    let input = Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents });
                    rtc.handle_input(input).unwrap();
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset) => {}
            Err(e) => panic!("udp recv: {e:?}"),
        }
        rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
    }

    if publisher {
        println!("{name} TOTAL sent audio_frames={a_sent} video_frames={v_sent}");
    } else {
        let dur = counting_since.map(|c| c.elapsed().as_secs_f64()).unwrap_or(1.0);
        let mut ks: Vec<_> = recv.keys().cloned().collect();
        ks.sort_by_key(|m| m.to_string());
        for m in ks {
            let (pt, n, b) = recv[&m];
            let codec = rtc.codec_config().find(|p| *p.pt() == pt).map(|p| format!("{:?}", p.spec().codec)).unwrap_or("?".into());
            println!("{name} TOTAL mid={m} pt={pt} codec={codec} rtp_packets={n} payload_bytes={b} avg_pps={:.1}", n as f64 / dur);
        }
    }
}

// ---------------------------------------------------------------- demo orchestrator

fn demo(args: &Args) {
    let ip = args.ip();
    let secs = args.num("--secs", 8);
    let exe = std::env::current_exe().unwrap();
    let ipstr = ip.to_string();
    let pubs = args.num("--pubs", 2) as usize;
    let subs = args.num("--subs", 1) as usize;
    let server_secs = (secs + 5).to_string();
    let expect = pubs.to_string();

    let mut server = Command::new(&exe)
        .args(["server", "--ip", &ipstr, "--secs", &server_secs])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn server");
    let server_pid = server.id();
    let sout = server.stdout.take().unwrap();
    let (ltx, lrx) = mpsc::channel::<String>();
    {
        let ltx = ltx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(sout).lines().map_while(Result::ok) {
                let _ = ltx.send(l);
            }
        });
    }
    let mut server_lines = vec![];
    loop {
        let l = lrx.recv_timeout(Duration::from_secs(10)).expect("server READY");
        println!("[server] {l}");
        let ready = l == "READY";
        server_lines.push(l);
        if ready {
            break;
        }
    }

    let spawn = |role: &str, name: &str| {
        let secs = secs.to_string();
        Command::new(&exe)
            .args([role, "--ip", &ipstr, "--name", name, "--secs", &secs, "--expect", &expect])
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn client")
    };
    let mut children = vec![];
    for i in 1..=pubs {
        let n = format!("p{i}");
        children.push((n.clone(), spawn("publisher", &n)));
    }
    std::thread::sleep(Duration::from_millis(300));
    for i in 1..=subs {
        let n = format!("s{i}");
        children.push((n.clone(), spawn("subscriber", &n)));
    }

    // Sample the server's OS thread count mid-run (2 publishers + 1 subscriber connected).
    std::thread::sleep(Duration::from_secs(secs / 2 + 1));
    let sample = || -> (String, f64) {
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("$p=Get-Process -Id {server_pid}; \"$($p.Threads.Count) $($p.TotalProcessorTime.TotalMilliseconds)\"")])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let mut it = out.split_whitespace();
        (it.next().unwrap_or("?").to_string(), it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0))
    };
    let (threads, cpu0) = sample();
    let w0 = Instant::now();
    std::thread::sleep(Duration::from_secs(2));
    let (_, cpu1) = sample();
    let cpu_pct = (cpu1 - cpu0) / w0.elapsed().as_millis() as f64 * 100.0;

    let outs: Vec<(String, String)> = children
        .into_iter()
        .map(|(n, c)| (n, String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).to_string()))
        .collect();
    let _ = server.wait();
    while let Ok(l) = lrx.recv_timeout(Duration::from_millis(500)) {
        server_lines.push(l);
    }
    for l in server_lines.iter().skip_while(|l| *l != "READY").skip(1) {
        println!("[server] {l}");
    }
    let verbose = outs.len() <= 4;
    let mut answers: Vec<(String, String)> = vec![];
    let mut addrs: Vec<(String, SocketAddr)> = vec![];
    for (n, o) in &outs {
        let mut in_sdp = false;
        let mut answer = String::new();
        for l in o.lines() {
            if l.ends_with("ANSWER_SDP_BEGIN") {
                in_sdp = true;
                continue;
            }
            if l.ends_with("ANSWER_SDP_END") {
                in_sdp = false;
                continue;
            }
            if in_sdp {
                answer.push_str(l);
                answer.push('\n');
                continue;
            }
            if let Some(a) = l.strip_prefix(&format!("{n} LOCAL_ADDR ")) {
                addrs.push((n.clone(), a.parse().unwrap()));
            }
            let key = l.contains("CONNECTED") || l.contains("TOTAL") || l.contains("FIRST_RTP") || l.contains("FAILED");
            if verbose || key {
                println!("[{n}] {l}");
            }
        }
        answers.push((n.clone(), answer));
    }

    println!("---- EVIDENCE ----");
    println!("clients: {pubs} publishers, {subs} subscribers");
    println!("server process threads (OS count, sampled mid-run): {threads}");
    println!("server CPU over a 2 s window mid-run: {cpu_pct:.1}% of one core");
    // A leak = another client's ip:port, or "ip port" (SDP candidate syntax), or its port number
    // as a token anywhere in what the server sent this client.
    let mut leaks = 0;
    for (who, answer) in &answers {
        for (other, sa) in addrs.iter().filter(|(o, _)| o != who) {
            let port = sa.port().to_string();
            let hit = answer.contains(&sa.to_string())
                || answer.contains(&format!("{} {}", sa.ip(), port))
                || answer.split(|c: char| !c.is_ascii_digit()).any(|t| t == port);
            if hit {
                leaks += 1;
                println!("LEAK: {other}'s address {sa} appears in the answer sent to {who}");
            }
        }
    }
    let mut cands: Vec<String> = answers
        .iter()
        .flat_map(|(_, a)| a.lines().filter(|l| l.starts_with("a=candidate")).map(|l| {
            // strip foundation + ufrag, keep address part, to show the distinct set
            l.split_whitespace().skip(4).take(4).collect::<Vec<_>>().join(" ")
        }))
        .collect();
    cands.sort();
    cands.dedup();
    println!("distinct candidate addresses the server sent to ALL clients: {cands:?}");
    println!("client addresses checked: {}; leaks found: {leaks}", addrs.len());
}
