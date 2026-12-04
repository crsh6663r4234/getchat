//! Passive ICE TCP. RFC 4571 carries complete str0m datagrams on each stream.
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

pub(super) struct TcpMedia {
    listener: TcpListener,
    connections: HashMap<SocketAddr, Connection>,
}

struct Connection {
    stream: TcpStream,
    read: Vec<u8>,
    write: VecDeque<u8>,
    last_read: Instant,
    authenticated: bool,
}

fn consume_frames(bytes: &mut Vec<u8>, mut handle: impl FnMut(&[u8])) {
    let mut pos = 0;
    while let Some(header) = bytes.get(pos..pos + 2) {
        let len = u16::from_be_bytes([header[0], header[1]]) as usize;
        let end = pos + 2 + len;
        let Some(frame) = bytes.get(pos + 2..end) else {
            break;
        };
        if !frame.is_empty() {
            handle(frame);
        }
        pos = end;
    }
    bytes.drain(..pos);
}

impl TcpMedia {
    pub(super) fn bind(addr: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            connections: HashMap::new(),
        })
    }

    pub(super) fn send(&mut self, address: SocketAddr, packet: &[u8]) {
        let Some(conn) = self.connections.get_mut(&address) else {
            return;
        };
        let Ok(len) = u16::try_from(packet.len()) else {
            return;
        };
        // Drop whole media datagrams when a receiver falls behind. Never truncate a frame.
        if conn.write.len() + packet.len() + 2 <= 256 * 1024 {
            conn.write.extend(len.to_be_bytes());
            conn.write.extend(packet);
        }
    }

    pub(super) fn accepted(&mut self, addr: SocketAddr) {
        if let Some(conn) = self.connections.get_mut(&addr) {
            conn.authenticated = true;
            conn.last_read = Instant::now();
        }
    }

    pub(super) fn poll(&mut self, mut handle: impl FnMut(SocketAddr, &[u8])) {
        let now = Instant::now();
        for _ in 0..8 {
            let Ok((stream, addr)) = self.listener.accept() else {
                break;
            };
            if self.connections.len() >= 128 || stream.set_nonblocking(true).is_err() {
                continue;
            }
            let _ = stream.set_nodelay(true);
            self.connections.insert(
                addr,
                Connection {
                    stream,
                    read: Vec::new(),
                    write: VecDeque::new(),
                    last_read: now,
                    authenticated: false,
                },
            );
        }
        self.connections.retain(|&addr, conn| {
            let ttl = if conn.authenticated { 60 } else { 5 };
            if now.duration_since(conn.last_read) >= Duration::from_secs(ttl) {
                return false;
            }
            let mut chunk = [0u8; 8192];
            // Bounded per-client budget keeps slow or busy streams off the UDP hot path.
            for _ in 0..4 {
                match conn.stream.read(&mut chunk) {
                    Ok(0) => return false,
                    Ok(n) => {
                        conn.read.extend_from_slice(&chunk[..n]);
                        consume_frames(&mut conn.read, |frame| handle(addr, frame));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => return false,
                }
            }
            while !conn.write.is_empty() {
                match conn.stream.write(conn.write.as_slices().0) {
                    Ok(0) => return false,
                    Ok(n) => {
                        conn.write.drain(..n);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => return false,
                }
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_header_payload_and_coalesced_null_frames() {
        let mut pending = Vec::new();
        let mut received = Vec::new();
        for chunk in [&[0][..], &[3, 1], &[2], &[3, 0, 0, 0, 1, 4, 0]] {
            pending.extend_from_slice(chunk);
            consume_frames(&mut pending, |f| received.push(f.to_vec()));
        }
        assert_eq!(received, vec![vec![1, 2, 3], vec![4]]);
        assert_eq!(pending, vec![0]);
    }
}
