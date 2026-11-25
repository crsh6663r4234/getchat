//! Random secrets and the forms they are stored or shown in.

use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};

/// `bytes` random bytes from the operating system, as lowercase hex.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "sessions, recovery keys and uploads use it")
)]
pub(crate) fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buffer);
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is stored of a session token: its SHA-256 as lowercase hex.
pub(crate) fn session_hash(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

/// RFC 4648 base32 in lowercase, without padding.
#[cfg_attr(not(test), expect(dead_code, reason = "recovery keys use it"))]
pub(crate) fn base32_lower(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut encoded = String::with_capacity((bytes.len() * 8).div_ceil(5));
    // The bits not yet written, `pending` of them, in the low end.
    let mut buffer: u32 = 0;
    let mut pending: u32 = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        pending += 8;
        while pending >= 5 {
            pending -= 5;
            encoded.push(char::from(ALPHABET[(buffer >> pending) as usize & 31]));
        }
        buffer &= (1 << pending) - 1;
    }
    if pending > 0 {
        encoded.push(char::from(
            ALPHABET[(buffer << (5 - pending)) as usize & 31],
        ));
    }
    encoded
}
