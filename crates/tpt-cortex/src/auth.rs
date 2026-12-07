// SPDX-License-Identifier: MIT OR Apache-2.0
//! Peer registration authentication (decision D6, challenge-response C2).
//!
//! On every new connection the server sends a fresh random nonce. A peer proves
//! knowledge of the family key by answering that nonce:
//!
//! `token = hex(HMAC-SHA256(key, peer_id_bytes || 0x00 || nonce_raw_bytes))`
//!
//! The nonce is 32 random bytes. It is bound to one connection, so a token
//! captured on one connection cannot be replayed on another. The server
//! recomputes the token and compares in constant time. Peer ids cannot contain
//! 0x00 (see `protocol::validate_peer_id`), so the separator is unambiguous.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

pub const MIN_KEY_BYTES: usize = 32;
/// Challenge nonce length in raw bytes (sent as 64 hex characters).
pub const NONCE_LEN: usize = 32;

/// A challenge nonce, as raw bytes.
pub type Nonce = [u8; NONCE_LEN];

#[derive(Clone)]
pub struct Authenticator {
    key: Vec<u8>,
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Authenticator(<redacted>)")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    BadHex,
    TooShort,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::BadHex => write!(f, "family key must be hex"),
            KeyError::TooShort => write!(f, "family key must be at least {MIN_KEY_BYTES} bytes"),
        }
    }
}

impl std::error::Error for KeyError {}

/// A fresh challenge nonce from the operating system's CSPRNG. Call once per
/// connection and never reuse it.
pub fn new_nonce() -> Result<Nonce, getrandom::Error> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce)?;
    Ok(nonce)
}

impl Authenticator {
    pub fn new(key: Vec<u8>) -> Result<Self, KeyError> {
        if key.len() < MIN_KEY_BYTES {
            return Err(KeyError::TooShort);
        }
        Ok(Self { key })
    }

    /// Parse a hex-encoded key (64 hex characters for 32 bytes).
    pub fn from_hex(hex: &str) -> Result<Self, KeyError> {
        Self::new(decode_hex(hex.trim()).ok_or(KeyError::BadHex)?)
    }

    /// The token a peer must present for `peer_id` on the connection that was
    /// given `nonce`.
    pub fn token_for(&self, peer_id: &str, nonce: &Nonce) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(peer_id.as_bytes());
        mac.update(&[0x00]);
        mac.update(nonce);
        encode_hex(&mac.finalize().into_bytes())
    }

    /// Check a presented token against the connection's nonce. Comparison does
    /// not leak where they differ.
    pub fn verify(&self, peer_id: &str, nonce: &Nonce, presented: &str) -> bool {
        let expected = self.token_for(peer_id, nonce);
        expected.as_bytes().ct_eq(presented.as_bytes()).into()
    }
}

pub fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth() -> Authenticator {
        Authenticator::new(vec![0x42; 32]).unwrap()
    }

    const N1: Nonce = [0x11; NONCE_LEN];
    const N2: Nonce = [0x22; NONCE_LEN];

    #[test]
    fn correct_token_verifies() {
        let a = auth();
        let t = a.token_for("alice-phone", &N1);
        assert!(a.verify("alice-phone", &N1, &t));
    }

    #[test]
    fn token_is_bound_to_peer_id() {
        let a = auth();
        let t = a.token_for("alice-phone", &N1);
        assert!(!a.verify("bob-laptop", &N1, &t));
    }

    #[test]
    fn token_is_bound_to_nonce() {
        let a = auth();
        let t = a.token_for("alice", &N1);
        assert!(!a.verify("alice", &N2, &t));
    }

    #[test]
    fn peer_id_only_token_is_refused() {
        // The retired scheme: HMAC(key, peer_id) with no nonce.
        let a = auth();
        let mut mac = HmacSha256::new_from_slice(&a.key).unwrap();
        mac.update(b"alice");
        let old = encode_hex(&mac.finalize().into_bytes());
        assert!(!a.verify("alice", &N1, &old));
    }

    #[test]
    fn nonce_is_used_as_raw_bytes_not_hex_text() {
        // A token over the hex text of the nonce must not verify.
        let a = auth();
        let mut mac = HmacSha256::new_from_slice(&a.key).unwrap();
        mac.update(b"alice");
        mac.update(&[0x00]);
        mac.update(encode_hex(&N1).as_bytes());
        let text_token = encode_hex(&mac.finalize().into_bytes());
        assert!(!a.verify("alice", &N1, &text_token));
    }

    #[test]
    fn wrong_key_is_rejected() {
        let t = auth().token_for("alice", &N1);
        let other = Authenticator::new(vec![0x43; 32]).unwrap();
        assert!(!other.verify("alice", &N1, &t));
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        let a = auth();
        assert!(!a.verify("alice", &N1, ""));
        assert!(!a.verify("alice", &N1, "zz"));
        assert!(!a.verify("alice", &N1, &a.token_for("alice", &N1)[..10]));
    }

    #[test]
    fn nonces_are_random_and_full_length() {
        let a = new_nonce().unwrap();
        let b = new_nonce().unwrap();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn short_keys_are_refused() {
        assert_eq!(
            Authenticator::new(vec![1; 16]).unwrap_err(),
            KeyError::TooShort
        );
        assert_eq!(
            Authenticator::from_hex("abc").unwrap_err(),
            KeyError::BadHex
        );
    }

    #[test]
    fn hex_key_round_trip() {
        let hex = encode_hex(&[0xAB; 32]);
        let a = Authenticator::from_hex(&hex).unwrap();
        assert_eq!(
            a.token_for("x", &N1),
            Authenticator::new(vec![0xAB; 32])
                .unwrap()
                .token_for("x", &N1)
        );
    }

    #[test]
    fn debug_does_not_print_key() {
        assert_eq!(format!("{:?}", auth()), "Authenticator(<redacted>)");
    }
}
