//! SDP admission for the Muhabbet media server.
mod tcp;

use std::{collections::HashMap, net::SocketAddr, time::Instant};

use str0m::{
    change::{SdpAnswer, SdpOffer, SdpPendingOffer},
    media::{Direction, MediaKind, Mid},
    net::{Protocol, Receive},
    rtp::RtpWrite,
    Candidate, Event, Input, Output, Rtc,
};

enum Command {
    Offer {
        call_id: String,
        connection: u64,
        seat: usize,
        sdp: String,
        reply: tokio::sync::oneshot::Sender<Result<String, String>>,
    },
    Remove(u64),
    Subscribe {
        connection: u64,
        call_id: String,
        active: Vec<Mid>,
        revision: u64,
        reply: tokio::sync::oneshot::Sender<Result<Option<String>, String>>,
    },
    Answer {
        connection: u64,
        call_id: String,
        revision: u64,
        sdp: String,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
}

#[derive(Clone)]
pub(crate) struct MediaWorker {
    commands: std::sync::mpsc::Sender<Command>,
    admission: std::sync::Arc<tokio::sync::Semaphore>,
}

impl MediaWorker {
    pub(crate) fn start(bind: SocketAddr, advertised: SocketAddr) -> std::io::Result<Self> {
        let socket = std::net::UdpSocket::bind(bind)?;
        let advertised = if advertised.port() == 0 {
            SocketAddr::new(advertised.ip(), socket.local_addr()?.port())
        } else {
            advertised
        };
        let tcp = tcp::TcpMedia::bind(socket.local_addr()?)?;
        let (commands, pending) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("call-media".into())
            .spawn(move || {
                let result = run_udp(
                    socket,
                    tcp,
                    advertised,
                    Peers::default(),
                    |peers| {
                        for _ in 0..32 {
                            match pending.try_recv() {
                                Ok(Command::Offer {
                                    call_id,
                                    connection,
                                    seat,
                                    sdp,
                                    reply,
                                }) => {
                                    if reply.is_closed() {
                                        continue;
                                    }
                                    let answer = accept_offer(&sdp, advertised, Instant::now())
                                        .map(|(peer, answer)| {
                                            peers.insert(connection, seat, call_id, peer);
                                            answer
                                        });
                                    if reply.send(answer).is_err() {
                                        peers.remove(connection);
                                    }
                                }
                                Ok(Command::Remove(connection)) => peers.remove(connection),
                                Ok(Command::Subscribe {
                                    connection,
                                    call_id,
                                    active,
                                    revision,
                                    reply,
                                }) => {
                                    let result =
                                        peers.subscribe(connection, &call_id, &active, revision);
                                    let _ = reply.send(result);
                                }
                                Ok(Command::Answer {
                                    connection,
                                    call_id,
                                    revision,
                                    sdp,
                                    reply,
                                }) => {
                                    let _ = reply
                                        .send(peers.answer(connection, &call_id, revision, &sdp));
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
                            }
                        }
                        true
                    },
                    |_, _| {},
                );
                if let Err(error) = result {
                    tracing::warn!(%error, "call media worker stopped");
                }
            })?;
        Ok(Self {
            commands,
            admission: std::sync::Arc::new(tokio::sync::Semaphore::new(128)),
        })
    }

    pub(crate) async fn offer(
        &self,
        connection: u64,
        seat: usize,
        call_id: String,
        sdp: String,
    ) -> Result<String, String> {
        let _slot = self
            .admission
            .try_acquire()
            .map_err(|_| "media queue full".to_owned())?;
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.commands
            .send(Command::Offer {
                call_id,
                connection,
                seat,
                sdp,
                reply,
            })
            .map_err(|_| "media queue unavailable".to_owned())?;
        answer
            .await
            .map_err(|_| "media worker stopped".to_owned())?
    }

    pub(crate) fn remove(&self, connection: u64) {
        // Revocation shares FIFO ordering with offers but is always admitted.
        let _ = self.commands.send(Command::Remove(connection));
    }

    pub(crate) async fn subscribe(
        &self,
        connection: u64,
        call_id: String,
        active: Vec<Mid>,
        revision: u64,
    ) -> Result<Option<String>, String> {
        let (reply, result) = tokio::sync::oneshot::channel();
        let _slot = self
            .admission
            .try_acquire()
            .map_err(|_| "media queue full".to_owned())?;
        self.commands
            .send(Command::Subscribe {
                connection,
                call_id,
                active,
                revision,
                reply,
            })
            .map_err(|_| "media queue unavailable".to_owned())?;
        result
            .await
            .map_err(|_| "media worker stopped".to_owned())?
    }

    pub(crate) async fn answer(
        &self,
        connection: u64,
        call_id: String,
        revision: u64,
        sdp: String,
    ) -> bool {
        let (reply, result) = tokio::sync::oneshot::channel();
        let Ok(_slot) = self.admission.try_acquire() else {
            return false;
        };
        if self
            .commands
            .send(Command::Answer {
                connection,
                call_id,
                revision,
                sdp,
                reply,
            })
            .is_err()
        {
            return false;
        }
        result.await.unwrap_or(false)
    }
}

/// Runs the media loop with a dedicated blocking receiver. The caller owns
/// the bound socket and decides which local address to advertise.
fn run_udp(
    socket: std::net::UdpSocket,
    mut tcp: tcp::TcpMedia,
    advertised: SocketAddr,
    mut peers: Peers,
    mut on_tick: impl FnMut(&mut Peers) -> bool,
    mut on_event: impl FnMut(u64, Event),
) -> std::io::Result<()> {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
    use std::time::Duration;

    let local = socket.local_addr()?;
    let wake_addr = if local.ip().is_unspecified() {
        SocketAddr::new(
            if local.is_ipv4() {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                std::net::Ipv6Addr::LOCALHOST.into()
            },
            local.port(),
        )
    } else {
        local
    };
    let reader = socket.try_clone()?;
    let stopped = Arc::new(AtomicBool::new(false));
    let reader_stopped = Arc::clone(&stopped);
    let (send, receive) = mpsc::sync_channel(512);
    let thread = std::thread::Builder::new()
        .name("call-udp-recv".into())
        .spawn(move || {
            let mut buffer = [0; 2048];
            while !reader_stopped.load(Ordering::Acquire) {
                match reader.recv_from(&mut buffer) {
                    Ok((len, source)) => {
                        if reader_stopped.load(Ordering::Acquire) {
                            break;
                        }
                        if let Err(mpsc::TrySendError::Disconnected(_)) =
                            send.try_send((source, buffer[..len].to_vec()))
                        {
                            break;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })?;

    let mut frames = Vec::new();
    while on_tick(&mut peers) {
        tcp.poll(|source, bytes| {
            if bytes.len() >= 12 && frames.len() < 4096 {
                frames.push((source, bytes.to_vec()));
            }
        });
        // A single TCP read can contain many datagrams. Drain str0m between
        // inputs so a burst cannot overwrite the preceding RTP event.
        for (source, bytes) in frames.drain(..) {
            peers.drive(Instant::now(), &socket, &mut tcp, &mut on_event);
            if peers.receive(Instant::now(), Protocol::Tcp, source, advertised, &bytes) {
                tcp.accepted(source);
            }
        }
        let now = Instant::now();
        let max_wait = Duration::from_millis(10);
        let wait =
            peers
                .drive(now, &socket, &mut tcp, &mut on_event)
                .map_or(max_wait, |deadline| {
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(max_wait)
                });
        match receive.recv_timeout(wait) {
            Ok((source, bytes)) => {
                peers.receive(Instant::now(), Protocol::Udp, source, advertised, &bytes);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    stopped.store(true, Ordering::Release);
    socket.send_to(&[0], wake_addr)?;
    thread
        .join()
        .map_err(|_| std::io::Error::other("call UDP receiver stopped unexpectedly"))
}

#[derive(Default)]
pub(crate) struct Peers {
    subscriptions: HashMap<u64, Vec<Mid>>,
    sequences: HashMap<(u64, Mid), SequenceSpace>,
    rooms: HashMap<u64, String>,
    seats: HashMap<u64, usize>,
    pending_offers: HashMap<u64, (u64, SdpPendingOffer)>,
    outputs: HashMap<u64, Vec<(Mid, MediaKind, Option<(u64, Mid)>)>>,
    last_keyframe_request: HashMap<(u64, Mid), Instant>,
    rtc: HashMap<u64, Rtc>,
    sources: HashMap<(Protocol, SocketAddr), u64>,
}

// A receiver's SSRC outlives individual publishers. Within one source
// preserve packet gaps and reordered retransmissions; on reuse start beyond
// the highest sequence already delivered on that output.
#[derive(Default)]
struct SequenceSpace {
    source: Option<(u64, Mid)>,
    delta: i128,
    minimum: u64,
    highest: u64,
}

impl SequenceSpace {
    fn translate(&mut self, source: (u64, Mid), input: u64) -> Option<u64> {
        if self.source != Some(source) {
            // Start in SRTP rollover counter zero. Late packets from a new
            // source must never reuse the previous source's packet indices.
            self.minimum = self.highest.checked_add(1)?;
            let next = self.minimum.max(1_000);
            self.delta = i128::from(next) - i128::from(input);
            self.source = Some(source);
        }
        let output = u64::try_from(i128::from(input) + self.delta).ok()?;
        if output < self.minimum {
            return None;
        }
        self.highest = self.highest.max(output);
        Some(output)
    }
}

// Each sender publishes three fixed MIDs (microphone, camera, screen).
// Each subscriber has the same triple per other seat, excluding its own.
pub(crate) fn output_mid(
    sender: usize,
    receiver: usize,
    source: Mid,
    kind: MediaKind,
) -> Option<Mid> {
    if sender == receiver || sender >= 10 || receiver >= 10 {
        return None;
    }
    let source = match (&*source, kind) {
        ("0", MediaKind::Audio) => 0,
        ("1", MediaKind::Video) => 1,
        ("2", MediaKind::Video) => 2,
        _ => return None,
    };
    let seat = sender - usize::from(sender > receiver);
    const OUTPUTS: [&str; 27] = [
        "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18",
        "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
    ];
    Some(Mid::from(OUTPUTS[3 * seat + source]))
}

impl Peers {
    fn subscribe(
        &mut self,
        connection: u64,
        call_id: &str,
        active: &[Mid],
        revision: u64,
    ) -> Result<Option<String>, String> {
        if self.rooms.get(&connection).map(String::as_str) != Some(call_id)
            || self.pending_offers.contains_key(&connection)
        {
            return Err("unavailable subscription".into());
        }
        let peer = self.rtc.get_mut(&connection).ok_or("unavailable peer")?;
        let mut api = peer.sdp_api();
        // Keep the negotiated SSRCs alive. Toggling inactive on empty
        // video slots can lose their receiver bindings in Chromium.
        self.subscriptions.insert(connection, active.to_vec());
        for &mid in active {
            api.set_direction(mid, Direction::SendOnly);
        }
        Ok(api.apply().map(|(offer, pending)| {
            self.pending_offers.insert(connection, (revision, pending));
            offer.to_sdp_string()
        }))
    }

    fn answer(&mut self, connection: u64, call_id: &str, revision: u64, sdp: &str) -> bool {
        if self.rooms.get(&connection).map(String::as_str) != Some(call_id)
            || !self
                .pending_offers
                .get(&connection)
                .is_some_and(|p| p.0 == revision)
        {
            return false;
        }
        let Ok(answer) = SdpAnswer::from_sdp_string(sdp) else {
            return false;
        };
        let Some((_, pending)) = self.pending_offers.remove(&connection) else {
            return false;
        };
        self.rtc
            .get_mut(&connection)
            .is_some_and(|peer| peer.sdp_api().accept_answer(pending, answer).is_ok())
    }
    /// Advance protocol timers and drain pending network and media output.
    /// The caller uses the earliest returned deadline for the next wake-up.
    fn drive(
        &mut self,
        now: Instant,
        socket: &std::net::UdpSocket,
        tcp: &mut tcp::TcpMedia,
        mut on_event: impl FnMut(u64, Event),
    ) -> Option<Instant> {
        let mut deadline = None;
        let mut closed = Vec::new();
        let mut packets = Vec::new();
        let mut keyframes = Vec::new();
        for (&id, peer) in &mut self.rtc {
            if !peer.is_alive() || peer.handle_input(Input::Timeout(now)).is_err() {
                closed.push(id);
                continue;
            }
            loop {
                match peer.poll_output() {
                    Ok(Output::Timeout(next)) => {
                        deadline =
                            Some(deadline.map_or(next, |current: Instant| current.min(next)));
                        break;
                    }
                    Ok(Output::Transmit(packet)) => {
                        if packet.proto == Protocol::Tcp {
                            tcp.send(packet.destination, &packet.contents);
                        } else if let Err(error) =
                            socket.send_to(&packet.contents, packet.destination)
                        {
                            tracing::trace!(%error, "could not send call media packet");
                        }
                    }
                    Ok(Output::Event(Event::MediaAdded(media)))
                        if media.direction == Direction::SendOnly =>
                    {
                        self.outputs
                            .entry(id)
                            .or_default()
                            .push((media.mid, media.kind, None));
                    }
                    Ok(Output::Event(Event::RtpPacket(packet))) => {
                        let codec = peer
                            .codec_config()
                            .find(|c| c.pt() == packet.header.payload_type)
                            .map(|c| c.spec().codec);
                        let mid = peer
                            .direct_api()
                            .stream_rx(&packet.header.ssrc)
                            .map(|s| s.mid());
                        if let (Some(codec), Some(mid)) = (codec, mid) {
                            packets.push((id, mid, codec, packet));
                        }
                    }
                    Ok(Output::Event(Event::KeyframeRequest(request))) => {
                        if let Some(source) = self
                            .outputs
                            .get(&id)
                            .and_then(|slots| slots.iter().find(|slot| slot.0 == request.mid))
                            .and_then(|slot| slot.2)
                        {
                            keyframes.push((id, source, request.kind));
                        }
                    }
                    Ok(Output::Event(event)) => on_event(id, event),
                    Err(_) => {
                        closed.push(id);
                        break;
                    }
                }
            }
        }
        for id in closed {
            self.remove(id);
        }
        for (receiver, source, kind) in keyframes {
            let Some(room) = self.rooms.get(&receiver) else {
                continue;
            };
            if self.rooms.get(&source.0) != Some(room)
                || self
                    .last_keyframe_request
                    .get(&source)
                    .is_some_and(|last| now.saturating_duration_since(*last).as_millis() < 500)
            {
                continue;
            }
            if let Some(peer) = self.rtc.get_mut(&source.0) {
                if let Some(stream) = peer.direct_api().stream_rx_by_mid(source.1, None) {
                    stream.request_keyframe(kind);
                    self.last_keyframe_request.insert(source, now);
                }
            }
        }
        for (sender, mid, codec, packet) in packets {
            let Some(room) = self.rooms.get(&sender) else {
                continue;
            };
            let kind = if codec.is_audio() {
                MediaKind::Audio
            } else {
                MediaKind::Video
            };
            for (&receiver, slots) in &mut self.outputs {
                if sender == receiver || self.rooms.get(&receiver) != Some(room) {
                    continue;
                }
                let source = (sender, mid);
                let Some(target) =
                    output_mid(self.seats[&sender], self.seats[&receiver], mid, kind)
                else {
                    continue;
                };
                let slot = slots.iter().position(|s| s.0 == target && s.1 == kind);
                if !self
                    .subscriptions
                    .get(&receiver)
                    .is_some_and(|mids| mids.contains(&target))
                {
                    continue;
                }
                let Some(slot) = slot else { continue };
                let Some(peer) = self.rtc.get_mut(&receiver) else {
                    continue;
                };
                let Some(pt) = peer
                    .codec_config()
                    .find(|c| c.spec().codec == codec)
                    .map(|c| c.pt())
                else {
                    continue;
                };
                let mut api = peer.direct_api();
                if let Some(stream) = api.stream_tx_by_mid(slots[slot].0, None) {
                    slots[slot].2 = Some(source);
                    let sequence = self.sequences.entry((receiver, slots[slot].0)).or_default();
                    let Some(number) = sequence.translate(source, *packet.seq_no) else {
                        continue;
                    };
                    stream.write_rtp(
                        RtpWrite::new(
                            pt,
                            number.into(),
                            packet.header.timestamp,
                            packet.timestamp,
                            packet.payload.clone(),
                        )
                        .marker(packet.header.marker),
                    );
                }
            }
        }
        deadline
    }

    pub(crate) fn insert(&mut self, id: u64, seat: usize, call_id: String, peer: Rtc) {
        self.remove(id);
        self.rooms.insert(id, call_id);
        self.seats.insert(id, seat);
        self.rtc.insert(id, peer);
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.rtc.remove(&id);
        self.rooms.remove(&id);
        self.seats.remove(&id);
        self.pending_offers.remove(&id);
        self.outputs.remove(&id);
        self.subscriptions.remove(&id);
        self.sequences.retain(|(receiver, _), sequence| {
            if sequence.source.is_some_and(|(sender, _)| sender == id) {
                sequence.source = None;
            }
            *receiver != id
        });
        for slots in self.outputs.values_mut() {
            for slot in slots {
                if slot.2.is_some_and(|(sender, _)| sender == id) {
                    slot.2 = None;
                }
            }
        }
        self.last_keyframe_request
            .retain(|(sender, _), _| *sender != id);
        self.sources.retain(|_, peer| *peer != id);
    }

    pub(crate) fn receive(
        &mut self,
        now: Instant,
        proto: Protocol,
        source: SocketAddr,
        destination: SocketAddr,
        bytes: &[u8],
    ) -> bool {
        let Ok(contents) = bytes.try_into() else {
            return false;
        };
        let input = Input::Receive(
            now,
            Receive {
                proto,
                source,
                destination,
                contents,
            },
        );
        let mut matches = self.rtc.iter().filter(|(_, peer)| peer.accepts(&input));
        let matched = matches.next().map(|(&id, _)| id);
        if matches.next().is_some() {
            return false;
        }
        // Learn only an accepted STUN source. Other unmatched packets must
        // never be delivered to a peer based solely on their packet contents.
        let stun = bytes.get(4..8) == Some(&[0x21, 0x12, 0xa4, 0x42])
            && bytes.first().is_some_and(|first| first & 0xc0 == 0);
        let dtls = bytes.first().is_some_and(|first| (20..=63).contains(first));
        let id = matched.or_else(|| {
            dtls.then(|| self.sources.get(&(proto, source)).copied())
                .flatten()
        });
        if let Some(id) = id {
            if let Some(peer) = self.rtc.get_mut(&id) {
                if peer.handle_input(input).is_ok() {
                    if stun && matched == Some(id) {
                        self.sources.insert((proto, source), id);
                    }
                    return true;
                }
            }
        }
        false
    }
}

/// Build a peer from an offer received over an authenticated call socket.
/// The caller must retain the returned peer and drive it on the shared UDP socket.
pub(crate) fn accept_offer(
    sdp: &str,
    advertised: SocketAddr,
    now: Instant,
) -> Result<(Rtc, String), String> {
    let offer = SdpOffer::from_sdp_string(sdp).map_err(|error| error.to_string())?;
    let candidate = Candidate::host(advertised, "udp").map_err(|error| error.to_string())?;
    let mut peer = Rtc::builder()
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .set_rtp_mode(true)
        .build(now);
    peer.add_local_candidate(candidate);
    peer.add_local_candidate(
        Candidate::builder()
            .tcp()
            .host(advertised)
            .tcptype(str0m::net::TcpType::Passive)
            .build()
            .map_err(|error| error.to_string())?,
    );
    let answer = peer
        .sdp_api()
        .accept_offer(offer)
        .map_err(|error| error.to_string())?;
    Ok((peer, answer.to_sdp_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use str0m::media::{Direction, MediaKind};

    #[test]
    fn retransmissions_preserve_gaps_across_source_changes() {
        let mut sequence = SequenceSpace::default();
        let first = (1, Mid::from("0"));
        let next = (2, Mid::from("0"));
        assert_eq!(sequence.translate(first, 65_535), Some(1_000));
        assert_eq!(sequence.translate(first, 65_537), Some(1_002));
        assert_eq!(sequence.translate(first, 65_536), Some(1_001));
        assert_eq!(sequence.translate(first, 65_535), Some(1_000));
        assert_eq!(sequence.translate(next, 55), Some(1_003));
        assert_eq!(sequence.translate(next, 54), None);
    }

    #[test]
    fn udp_worker_stops_without_waiting_for_network_traffic() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ticks = 0;
            let outcome = run_udp(
                socket,
                tcp::TcpMedia::bind(addr).unwrap(),
                addr,
                Peers::default(),
                |_| {
                    ticks += 1;
                    ticks < 2
                },
                |_, _| {},
            );
            done.send(outcome).unwrap();
        });
        result
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn publisher_answer_receives_audio_and_only_advertises_server_candidate() {
        let now = Instant::now();
        let mut publisher = Rtc::builder().build(now);
        publisher.add_local_candidate(
            Candidate::host("127.0.0.1:40200".parse().unwrap(), "udp").unwrap(),
        );
        let mut api = publisher.sdp_api();
        api.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (offer, _) = api.apply().unwrap();
        let (_, answer) = accept_offer(
            &offer.to_sdp_string(),
            "127.0.0.1:38242".parse().unwrap(),
            now,
        )
        .unwrap();
        assert!(answer.lines().any(|line| line.trim_end() == "a=recvonly"));
        let candidates: Vec<_> = answer
            .lines()
            .filter(|line| line.starts_with("a=candidate:"))
            .collect();
        assert!(!candidates.is_empty());
        assert!(candidates
            .iter()
            .any(|line| line.contains("tcptype passive")));
        assert!(candidates
            .iter()
            .all(|line| line.contains("127.0.0.1 38242")));
    }

    #[test]
    fn rejects_malformed_offer() {
        assert!(accept_offer(
            "invalid SDP",
            "127.0.0.1:38242".parse().unwrap(),
            Instant::now()
        )
        .is_err());
    }
}
