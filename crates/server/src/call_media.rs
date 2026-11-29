//! SDP admission for the Muhabbet media server.

use std::{collections::HashMap, net::SocketAddr, time::Instant};

use str0m::{
    change::SdpOffer,
    media::{Direction, MediaKind, Mid},
    net::{Protocol, Receive},
    rtp::RtpWrite,
    Candidate, Event, Input, Output, Rtc,
};

enum Command {
    Offer {
        call_id: String,
        connection: u64,
        sdp: String,
        reply: tokio::sync::oneshot::Sender<Result<String, String>>,
    },
    Remove(u64),
}

#[derive(Clone)]
pub(crate) struct MediaWorker {
    commands: std::sync::mpsc::SyncSender<Command>,
}

impl MediaWorker {
    pub(crate) fn start(bind: SocketAddr, advertised: SocketAddr) -> std::io::Result<Self> {
        let socket = std::net::UdpSocket::bind(bind)?;
        let (commands, pending) = std::sync::mpsc::sync_channel(128);
        std::thread::Builder::new()
            .name("call-media".into())
            .spawn(move || {
                let result = run_udp(
                    socket,
                    advertised,
                    Peers::default(),
                    |peers| {
                        for _ in 0..32 {
                            match pending.try_recv() {
                                Ok(Command::Offer {
                                    call_id,
                                    connection,
                                    sdp,
                                    reply,
                                }) => {
                                    if reply.is_closed() {
                                        continue;
                                    }
                                    let answer = accept_offer(&sdp, advertised, Instant::now())
                                        .map(|(peer, answer)| {
                                            peers.insert(connection, call_id, peer);
                                            answer
                                        });
                                    if reply.send(answer).is_err() {
                                        peers.remove(connection);
                                    }
                                }
                                Ok(Command::Remove(connection)) => peers.remove(connection),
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
        Ok(Self { commands })
    }

    pub(crate) async fn offer(
        &self,
        connection: u64,
        call_id: String,
        sdp: String,
    ) -> Result<String, String> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.commands
            .try_send(Command::Offer {
                call_id,
                connection,
                sdp,
                reply,
            })
            .map_err(|_| "media queue unavailable".to_owned())?;
        answer
            .await
            .map_err(|_| "media worker stopped".to_owned())?
    }

    pub(crate) fn remove(&self, connection: u64) {
        let _ = self.commands.try_send(Command::Remove(connection));
    }
}

/// Runs the media loop with a dedicated blocking receiver. The caller owns
/// the bound socket and decides which local address to advertise.
pub(crate) fn run_udp(
    socket: std::net::UdpSocket,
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

    while on_tick(&mut peers) {
        let now = Instant::now();
        let max_wait = Duration::from_millis(10);
        let wait = peers
            .drive(now, &socket, &mut on_event)
            .map_or(max_wait, |deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(max_wait)
            });
        match receive.recv_timeout(wait) {
            Ok((source, bytes)) => peers.receive(Instant::now(), source, advertised, &bytes),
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
    rooms: HashMap<u64, String>,
    outputs: HashMap<u64, Vec<(Mid, MediaKind, Option<(u64, Mid)>)>>,
    last_keyframe_request: HashMap<(u64, Mid), Instant>,
    rtc: HashMap<u64, Rtc>,
    sources: HashMap<SocketAddr, u64>,
}

impl Peers {
    /// Advance protocol timers and drain pending network and media output.
    /// The caller uses the earliest returned deadline for the next wake-up.
    pub(crate) fn drive(
        &mut self,
        now: Instant,
        socket: &std::net::UdpSocket,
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
                        if let Err(error) = socket.send_to(&packet.contents, packet.destination) {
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
                let slot = slots
                    .iter()
                    .position(|s| s.2 == Some(source))
                    .or_else(|| slots.iter().position(|s| s.1 == kind && s.2.is_none()));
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
                    stream.write_rtp(
                        RtpWrite::new(
                            pt,
                            packet.seq_no,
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

    pub(crate) fn insert(&mut self, id: u64, call_id: String, peer: Rtc) {
        self.remove(id);
        self.rooms.insert(id, call_id);
        self.rtc.insert(id, peer);
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.rtc.remove(&id);
        self.rooms.remove(&id);
        self.outputs.remove(&id);
        self.last_keyframe_request
            .retain(|(sender, _), _| *sender != id);
        self.sources.retain(|_, peer| *peer != id);
    }

    pub(crate) fn receive(
        &mut self,
        now: Instant,
        source: SocketAddr,
        destination: SocketAddr,
        bytes: &[u8],
    ) {
        let Ok(contents) = bytes.try_into() else {
            return;
        };
        let input = Input::Receive(
            now,
            Receive {
                proto: Protocol::Udp,
                source,
                destination,
                contents,
            },
        );
        let mut matches = self.rtc.iter().filter(|(_, peer)| peer.accepts(&input));
        let matched = matches.next().map(|(&id, _)| id);
        if matches.next().is_some() {
            return;
        }
        // Learn only an accepted STUN source. Other unmatched packets must
        // never be delivered to a peer based solely on their packet contents.
        let stun = bytes.get(4..8) == Some(&[0x21, 0x12, 0xa4, 0x42])
            && bytes.first().is_some_and(|first| first & 0xc0 == 0);
        let dtls = bytes.first().is_some_and(|first| (20..=63).contains(first));
        let id = matched.or_else(|| dtls.then(|| self.sources.get(&source).copied()).flatten());
        if let Some(id) = id {
            if let Some(peer) = self.rtc.get_mut(&id) {
                if peer.handle_input(input).is_ok() && stun && matched == Some(id) {
                    self.sources.insert(source, id);
                }
            }
        }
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
    fn udp_worker_stops_without_waiting_for_network_traffic() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ticks = 0;
            let outcome = run_udp(
                socket,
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
