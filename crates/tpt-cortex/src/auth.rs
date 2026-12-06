// SPDX-License-Identifier: MIT OR Apache-2.0
//! Peer registration authentication (decision D6).
//!
//! A peer proves knowledge of the family key with
//! `token = hex(HMAC-SHA256(key, peer_id))`. The server recomputes the token
//! and compares in constant time.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

pub const MIN_KEY_BYTES: usize = 32;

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

    /// The token a peer must present for `peer_id`.
    pub fn token_for(&self, peer_id: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(peer_id.as_bytes());
        encode_hex(&mac.finalize().into_bytes())
    }

    /// Check a presented token. Comparison does not leak where they differ.
    pub fn verify(&self, peer_id: &str, presented: &str) -> bool {
        let expected = self.token_for(peer_id);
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
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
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

    #[test]
    fn correct_token_verifies() {
        let a = auth();
        let t = a.token_for("alice-phone");
        assert!(a.verify("alice-phone", &t));
    }

    #[test]
    fn token_is_bound_to_peer_id() {
        let a = auth();
        let t = a.token_for("alice-phone");
        assert!(!a.verify("bob-laptop", &t));
    }

    #[test]
    fn wrong_key_is_rejected() {
        let t = auth().token_for("alice");
        let other = Authenticator::new(vec![0x43; 32]).unwrap();
        assert!(!other.verify("alice", &t));
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        let a = auth();
        assert!(!a.verify("alice", ""));
        assert!(!a.verify("alice", "zz"));
        assert!(!a.verify("alice", &a.token_for("alice")[..10]));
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
            a.token_for("x"),
            Authenticator::new(vec![0xAB; 32]).unwrap().token_for("x")
        );
    }

    #[test]
    fn debug_does_not_print_key() {
        assert_eq!(format!("{:?}", auth()), "Authenticator(<redacted>)");
    }
}
