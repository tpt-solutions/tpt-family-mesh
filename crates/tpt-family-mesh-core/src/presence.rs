// SPDX-License-Identifier: MIT OR Apache-2.0
//! Heartbeats and presence on channel 0 (spec section 3.1).
//!
//! Channel 0 also carries Yjs state-vector messages, whose tags are 1 and 2
//! (see `sync::SyncMsg`). The heartbeat uses tag 3, so the two never collide.
//!
//! Heartbeat payload, 5 bytes:
//!
//! ```text
//! tag: u8 = 3 | sequence: u32 BE
//! ```
//!
//! The tracker does not read a clock. Every call that depends on time takes
//! `now_ms`, a monotonic millisecond value supplied by the caller. In the
//! browser that is `Date.now()` passed in from JavaScript.

use std::collections::BTreeMap;

/// Tag byte of a heartbeat message on channel 0.
pub const TAG_HEARTBEAT: u8 = 3;
/// Encoded heartbeat length: tag + u32 sequence.
pub const HEARTBEAT_LEN: usize = 5;
/// A peer with no heartbeat for this long is reported offline.
pub const DEFAULT_TIMEOUT_MS: u64 = 15_000;

/// Errors from decoding a channel-0 presence message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceError {
    /// The message is empty.
    Empty,
    /// The tag is not a presence tag.
    UnknownTag(u8),
    /// The length does not match the message type. Holds the length seen.
    BadLength(usize),
}

impl std::fmt::Display for PresenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PresenceError::Empty => write!(f, "empty presence message"),
            PresenceError::UnknownTag(t) => write!(f, "unknown presence tag {t}"),
            PresenceError::BadLength(n) => {
                write!(f, "heartbeat must be {HEARTBEAT_LEN} bytes, got {n}")
            }
        }
    }
}

impl std::error::Error for PresenceError {}

/// Encode a heartbeat carrying `sequence`.
pub fn encode_heartbeat(sequence: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEARTBEAT_LEN);
    out.push(TAG_HEARTBEAT);
    out.extend_from_slice(&sequence.to_be_bytes());
    out
}

/// Decode a heartbeat and return its sequence number.
pub fn decode_heartbeat(bytes: &[u8]) -> Result<u32, PresenceError> {
    let (&tag, body) = bytes.split_first().ok_or(PresenceError::Empty)?;
    if tag != TAG_HEARTBEAT {
        return Err(PresenceError::UnknownTag(tag));
    }
    if bytes.len() != HEARTBEAT_LEN {
        return Err(PresenceError::BadLength(bytes.len()));
    }
    Ok(u32::from_be_bytes([body[0], body[1], body[2], body[3]]))
}

/// A change of state reported by the tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenceEvent {
    Online(String),
    Offline(String),
}

#[derive(Debug, Clone)]
struct Entry {
    last_seen_ms: u64,
    last_sequence: u32,
    online: bool,
}

/// Tracks last-seen time per peer and reports online/offline transitions.
///
/// A peer is online while `now_ms - last_seen_ms < timeout_ms`. It goes
/// offline on the first `poll` at or after the timeout.
#[derive(Debug, Clone)]
pub struct PresenceTracker {
    timeout_ms: u64,
    peers: BTreeMap<String, Entry>,
}

impl Default for PresenceTracker {
    fn default() -> Self {
        Self::new(DEFAULT_TIMEOUT_MS)
    }
}

impl PresenceTracker {
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            peers: BTreeMap::new(),
        }
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Record a heartbeat from `peer`. Returns `Some(Online)` if this heartbeat
    /// brought the peer online, and `None` if it was already online.
    pub fn on_heartbeat(
        &mut self,
        peer: &str,
        sequence: u32,
        now_ms: u64,
    ) -> Option<PresenceEvent> {
        match self.peers.get_mut(peer) {
            Some(entry) => {
                entry.last_seen_ms = now_ms;
                entry.last_sequence = sequence;
                if entry.online {
                    None
                } else {
                    entry.online = true;
                    Some(PresenceEvent::Online(peer.to_string()))
                }
            }
            None => {
                self.peers.insert(
                    peer.to_string(),
                    Entry {
                        last_seen_ms: now_ms,
                        last_sequence: sequence,
                        online: true,
                    },
                );
                Some(PresenceEvent::Online(peer.to_string()))
            }
        }
    }

    /// Mark peers offline whose last heartbeat is at least `timeout_ms` old.
    /// Returns the transitions in peer-name order.
    pub fn poll(&mut self, now_ms: u64) -> Vec<PresenceEvent> {
        let timeout = self.timeout_ms;
        let mut events = Vec::new();
        for (name, entry) in self.peers.iter_mut() {
            if entry.online && now_ms.saturating_sub(entry.last_seen_ms) >= timeout {
                entry.online = false;
                events.push(PresenceEvent::Offline(name.clone()));
            }
        }
        events
    }

    /// Whether `peer` is online as of the last `on_heartbeat` or `poll`.
    pub fn is_online(&self, peer: &str) -> bool {
        self.peers.get(peer).is_some_and(|e| e.online)
    }

    /// Names of all peers currently online, in sorted order.
    pub fn online_peers(&self) -> Vec<String> {
        self.peers
            .iter()
            .filter(|(_, e)| e.online)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Time of the last heartbeat from `peer`, if any was seen.
    pub fn last_seen(&self, peer: &str) -> Option<u64> {
        self.peers.get(peer).map(|e| e.last_seen_ms)
    }

    /// Sequence number of the last heartbeat from `peer`, if any was seen.
    pub fn last_sequence(&self, peer: &str) -> Option<u32> {
        self.peers.get(peer).map(|e| e.last_sequence)
    }

    /// Forget a peer entirely, for example after it is revoked.
    pub fn remove(&mut self, peer: &str) -> bool {
        self.peers.remove(peer).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn online(name: &str) -> PresenceEvent {
        PresenceEvent::Online(name.to_string())
    }

    fn offline(name: &str) -> PresenceEvent {
        PresenceEvent::Offline(name.to_string())
    }

    #[test]
    fn heartbeat_round_trip() {
        for seq in [0u32, 1, 0x0102_0304, u32::MAX] {
            let bytes = encode_heartbeat(seq);
            assert_eq!(bytes.len(), HEARTBEAT_LEN);
            assert_eq!(decode_heartbeat(&bytes), Ok(seq));
        }
        assert_eq!(encode_heartbeat(0x0102_0304), vec![3, 1, 2, 3, 4]);
    }

    #[test]
    fn bad_tag_is_rejected() {
        let mut bytes = encode_heartbeat(5);
        bytes[0] = 1; // a Yjs state-vector tag on channel 0
        assert_eq!(decode_heartbeat(&bytes), Err(PresenceError::UnknownTag(1)));
        assert_eq!(
            decode_heartbeat(&[0, 0, 0, 0, 0]),
            Err(PresenceError::UnknownTag(0))
        );
        assert_eq!(
            decode_heartbeat(&[255, 0, 0, 0, 0]),
            Err(PresenceError::UnknownTag(255))
        );
    }

    #[test]
    fn empty_and_truncated_are_rejected() {
        assert_eq!(decode_heartbeat(&[]), Err(PresenceError::Empty));
        let bytes = encode_heartbeat(9);
        for n in 1..HEARTBEAT_LEN {
            assert_eq!(
                decode_heartbeat(&bytes[..n]),
                Err(PresenceError::BadLength(n)),
                "len {n}"
            );
        }
    }

    #[test]
    fn trailing_bytes_are_rejected() {
        let mut bytes = encode_heartbeat(9);
        bytes.push(0);
        assert_eq!(decode_heartbeat(&bytes), Err(PresenceError::BadLength(6)));
    }

    #[test]
    fn first_heartbeat_brings_peer_online() {
        let mut t = PresenceTracker::default();
        assert_eq!(t.timeout_ms(), DEFAULT_TIMEOUT_MS);
        assert_eq!(t.on_heartbeat("alice", 0, 100), Some(online("alice")));
        assert!(t.is_online("alice"));
        assert_eq!(t.on_heartbeat("alice", 1, 200), None);
        assert_eq!(t.last_seen("alice"), Some(200));
        assert_eq!(t.last_sequence("alice"), Some(1));
    }

    #[test]
    fn silence_past_timeout_goes_offline() {
        let mut t = PresenceTracker::new(15_000);
        t.on_heartbeat("bob", 0, 0);
        assert!(t.poll(14_999).is_empty());
        assert!(t.is_online("bob"));
        assert_eq!(t.poll(15_000), vec![offline("bob")]);
        assert!(!t.is_online("bob"));
        // Reported once, not on every poll.
        assert!(t.poll(60_000).is_empty());
    }

    #[test]
    fn heartbeat_refreshes_presence() {
        let mut t = PresenceTracker::new(1_000);
        t.on_heartbeat("carol", 0, 0);
        assert_eq!(t.on_heartbeat("carol", 1, 900), None);
        // 1500 ms after the first heartbeat, but only 600 ms after the second.
        assert!(t.poll(1_500).is_empty());
        assert!(t.is_online("carol"));
        assert_eq!(t.poll(1_900), vec![offline("carol")]);
    }

    #[test]
    fn returning_peer_comes_back_online() {
        let mut t = PresenceTracker::new(100);
        t.on_heartbeat("dan", 0, 0);
        assert_eq!(t.poll(100), vec![offline("dan")]);
        assert_eq!(t.on_heartbeat("dan", 7, 150), Some(online("dan")));
        assert!(t.is_online("dan"));
    }

    #[test]
    fn multiple_peers_are_tracked_independently() {
        let mut t = PresenceTracker::new(1_000);
        t.on_heartbeat("b", 0, 0);
        t.on_heartbeat("a", 0, 500);
        t.on_heartbeat("c", 0, 900);
        assert_eq!(t.online_peers(), vec!["a", "b", "c"]);
        // At 1000, only b (last seen 0) has timed out.
        assert_eq!(t.poll(1_000), vec![offline("b")]);
        assert_eq!(t.online_peers(), vec!["a", "c"]);
        assert_eq!(t.poll(1_500), vec![offline("a")]);
        assert_eq!(t.online_peers(), vec!["c"]);
        assert!(t.remove("c"));
        assert!(!t.remove("c"));
        assert!(t.online_peers().is_empty());
    }

    #[test]
    fn clock_going_backwards_does_not_panic_or_expire() {
        let mut t = PresenceTracker::new(100);
        t.on_heartbeat("eve", 0, 500);
        assert!(t.poll(10).is_empty());
        assert!(t.is_online("eve"));
    }
}
