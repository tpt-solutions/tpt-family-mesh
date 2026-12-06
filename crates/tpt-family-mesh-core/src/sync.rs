// SPDX-License-Identifier: MIT OR Apache-2.0
//! Yjs update transport and state-vector sync (spec section 6, Phase 5).
//!
//! This is the native side, using `yrs`. The browser side uses JS Yjs. Both
//! speak the same binary v1 update format on the wire.
//!
//! Flow on connect:
//! 1. Each peer sends its state vector (a compact summary of what it has).
//! 2. Each peer computes the diff the other is missing and sends it.
//! 3. Large diffs are split into blob chunks, so a far-behind peer gets
//!    multi-frame transfers that respect the 60 KB frame limit.
//!
//! Live edits go through [`Batcher`]: lists flush every 50 ms, calendar every
//! 500 ms, and chat immediately (interval 0).

use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{merge_updates_v1, Doc, ReadTxn, StateVector, Transact, Update};

#[derive(Debug)]
pub enum SyncError {
    /// Bytes are not a valid state vector or update.
    Decode,
    /// Merging buffered updates failed.
    Merge,
    /// Unknown sync message tag.
    UnknownTag(u8),
    /// Message is empty.
    Empty,
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::Decode => write!(f, "invalid state vector or update"),
            SyncError::Merge => write!(f, "could not merge updates"),
            SyncError::UnknownTag(t) => write!(f, "unknown sync message tag {t}"),
            SyncError::Empty => write!(f, "empty sync message"),
        }
    }
}

impl std::error::Error for SyncError {}

/// Flush interval for tpt-lists, in milliseconds.
pub const LISTS_FLUSH_MS: u64 = 50;
/// Flush interval for tpt-calendar, in milliseconds.
pub const CALENDAR_FLUSH_MS: u64 = 500;
/// Chat is append-only and low volume, so it is sent immediately.
pub const CHAT_FLUSH_MS: u64 = 0;

/// The encoded state vector of a document.
pub fn state_vector(doc: &Doc) -> Vec<u8> {
    doc.transact().state_vector().encode_v1()
}

/// The update a remote peer is missing, given its encoded state vector.
pub fn diff_since(doc: &Doc, remote_state_vector: &[u8]) -> Result<Vec<u8>, SyncError> {
    let sv = StateVector::decode_v1(remote_state_vector).map_err(|_| SyncError::Decode)?;
    Ok(doc.transact().encode_diff_v1(&sv))
}

/// Apply an encoded v1 update to a document.
pub fn apply_update(doc: &Doc, update: &[u8]) -> Result<(), SyncError> {
    let update = Update::decode_v1(update).map_err(|_| SyncError::Decode)?;
    doc.transact_mut().apply_update(update);
    Ok(())
}

/// Collects live updates and emits one merged update per flush interval.
#[derive(Debug)]
pub struct Batcher {
    interval_ms: u64,
    pending: Vec<Vec<u8>>,
    window_start_ms: Option<u64>,
}

impl Batcher {
    pub fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms,
            pending: Vec::new(),
            window_start_ms: None,
        }
    }

    /// Add an update. Returns a merged update if the interval has elapsed.
    pub fn push(&mut self, update: Vec<u8>, now_ms: u64) -> Result<Option<Vec<u8>>, SyncError> {
        if self.window_start_ms.is_none() {
            self.window_start_ms = Some(now_ms);
        }
        self.pending.push(update);
        self.poll(now_ms)
    }

    /// Flush if the window has elapsed. Call this from a timer as well.
    pub fn poll(&mut self, now_ms: u64) -> Result<Option<Vec<u8>>, SyncError> {
        match self.window_start_ms {
            Some(start) if now_ms.saturating_sub(start) >= self.interval_ms => self.flush(),
            _ => Ok(None),
        }
    }

    /// Emit everything pending, merged into one update.
    pub fn flush(&mut self) -> Result<Option<Vec<u8>>, SyncError> {
        self.window_start_ms = None;
        if self.pending.is_empty() {
            return Ok(None);
        }
        let refs: Vec<&[u8]> = self.pending.iter().map(Vec::as_slice).collect();
        let merged = if refs.len() == 1 {
            refs[0].to_vec()
        } else {
            merge_updates_v1(&refs).map_err(|_| SyncError::Merge)?
        };
        self.pending.clear();
        Ok(Some(merged))
    }
}

/// Sync messages carried in frame payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncMsg {
    /// Sent on channel 0 at connect time.
    StateVector(Vec<u8>),
    /// Sent on channels 1-4 for live or catch-up updates.
    Update(Vec<u8>),
}

const TAG_STATE_VECTOR: u8 = 1;
const TAG_UPDATE: u8 = 2;

impl SyncMsg {
    pub fn encode(&self) -> Vec<u8> {
        let (tag, body) = match self {
            SyncMsg::StateVector(b) => (TAG_STATE_VECTOR, b),
            SyncMsg::Update(b) => (TAG_UPDATE, b),
        };
        let mut out = Vec::with_capacity(1 + body.len());
        out.push(tag);
        out.extend_from_slice(body);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SyncError> {
        let (&tag, body) = bytes.split_first().ok_or(SyncError::Empty)?;
        match tag {
            TAG_STATE_VECTOR => Ok(SyncMsg::StateVector(body.to_vec())),
            TAG_UPDATE => Ok(SyncMsg::Update(body.to_vec())),
            other => Err(SyncError::UnknownTag(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::{chunk_blob, parse_chunk, BlobReceiver, CHUNK_DATA_MAX};
    use crate::MAX_PAYLOAD;
    use std::time::Instant;
    use yrs::types::GetString;
    use yrs::{Array, Map, Text};

    /// One full sync round: each side sends its state vector, then the diff.
    fn sync_pair(a: &Doc, b: &Doc) {
        let sv_a = state_vector(a);
        let sv_b = state_vector(b);
        let to_b = diff_since(a, &sv_b).unwrap();
        let to_a = diff_since(b, &sv_a).unwrap();
        apply_update(b, &to_b).unwrap();
        apply_update(a, &to_a).unwrap();
    }

    #[test]
    fn concurrent_edits_converge() {
        let a = Doc::new();
        let b = Doc::new();
        // Shared starting point.
        {
            let t = a.get_or_insert_text("note");
            let mut txn = a.transact_mut();
            t.insert(&mut txn, 0, "hello");
        }
        sync_pair(&a, &b);

        // Both sides edit the same text and the same map key while disconnected.
        {
            let t = a.get_or_insert_text("note");
            let m = a.get_or_insert_map("meta");
            let mut txn = a.transact_mut();
            t.insert(&mut txn, 5, " alice");
            m.insert(&mut txn, "by", "alice");
        }
        {
            let t = b.get_or_insert_text("note");
            let m = b.get_or_insert_map("meta");
            let mut txn = b.transact_mut();
            t.insert(&mut txn, 5, " bob");
            m.insert(&mut txn, "by", "bob");
        }

        sync_pair(&a, &b);

        let text_a = a.get_or_insert_text("note").get_string(&a.transact());
        let text_b = b.get_or_insert_text("note").get_string(&b.transact());
        assert_eq!(text_a, text_b, "text must converge");
        assert!(text_a.starts_with("hello"));
        assert!(text_a.contains("alice") && text_a.contains("bob"));
    }

    #[test]
    fn diff_for_up_to_date_peer_is_tiny() {
        let a = Doc::new();
        let b = Doc::new();
        {
            let arr = a.get_or_insert_array("items");
            let mut txn = a.transact_mut();
            for i in 0..1000 {
                arr.push_back(&mut txn, i as f64);
            }
        }
        sync_pair(&a, &b);
        let diff = diff_since(&a, &state_vector(&b)).unwrap();
        assert!(diff.len() < 64, "up-to-date diff was {} bytes", diff.len());
    }

    #[test]
    fn large_document_syncs_in_under_five_seconds() {
        // Spec verification: two peers sync a 10k-item doc in under 5 s.
        let a = Doc::new();
        let b = Doc::new();
        {
            let arr = a.get_or_insert_array("items");
            let mut txn = a.transact_mut();
            for i in 0..10_000 {
                arr.push_back(&mut txn, format!("item {i}"));
            }
        }
        let start = Instant::now();
        sync_pair(&a, &b);
        let elapsed = start.elapsed();
        assert_eq!(b.get_or_insert_array("items").len(&b.transact()), 10_000);
        assert!(elapsed.as_secs_f64() < 5.0, "sync took {elapsed:?}");
    }

    #[test]
    fn far_behind_peer_gets_a_multi_frame_transfer() {
        // The diff is larger than one frame. Split it into blob chunks, send
        // them, then reassemble and apply on the other side.
        let a = Doc::new();
        let b = Doc::new();
        {
            let t = a.get_or_insert_text("log");
            let mut txn = a.transact_mut();
            for i in 0..3000 {
                t.insert(&mut txn, i * 3, "some history text ");
            }
        }
        let diff = diff_since(&a, &state_vector(&b)).unwrap();
        assert!(diff.len() > MAX_PAYLOAD, "diff only {} bytes", diff.len());

        let hash: [u8; 32] = sha2_digest(&diff);
        let frames = chunk_blob([0x42; 16], &diff).unwrap();
        assert!(frames.len() > 1);
        let first = parse_chunk(&frames[0]).unwrap();
        let mut rx = BlobReceiver::new(&first, 0).unwrap();
        // Deliver out of order to exercise reassembly.
        for f in frames.iter().rev() {
            rx.accept(&parse_chunk(f).unwrap(), 1).unwrap();
        }
        let reassembled = rx.finish(&hash).unwrap();
        apply_update(&b, &reassembled).unwrap();
        assert_eq!(
            b.get_or_insert_text("log").get_string(&b.transact()),
            a.get_or_insert_text("log").get_string(&a.transact())
        );
        assert!(CHUNK_DATA_MAX < diff.len());
    }

    fn sha2_digest(data: &[u8]) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::digest(data).into()
    }

    #[test]
    fn batcher_flushes_at_interval_and_merges() {
        let a = Doc::new();
        let mut updates = Vec::new();
        let t = a.get_or_insert_text("list");
        for (i, word) in ["a", "b", "c"].iter().enumerate() {
            let before = state_vector(&a);
            {
                let mut txn = a.transact_mut();
                t.insert(&mut txn, i as u32, word);
            }
            let u = diff_since(&a, &before).unwrap();
            updates.push(u);
        }
        let mut batch = Batcher::new(LISTS_FLUSH_MS);
        assert_eq!(batch.push(updates[0].clone(), 0).unwrap(), None);
        assert_eq!(batch.push(updates[1].clone(), 20).unwrap(), None);
        assert_eq!(batch.poll(49).unwrap(), None);
        let merged = batch
            .push(updates[2].clone(), 50)
            .unwrap()
            .expect("flush at 50 ms");

        let b = Doc::new();
        apply_update(&b, &merged).unwrap();
        assert_eq!(
            b.get_or_insert_text("list").get_string(&b.transact()),
            "abc"
        );
        assert_eq!(batch.flush().unwrap(), None, "nothing left after flush");
    }

    #[test]
    fn chat_interval_zero_sends_immediately() {
        let mut chat = Batcher::new(CHAT_FLUSH_MS);
        let out = chat.push(vec![1, 2, 3], 0).unwrap();
        assert_eq!(out, Some(vec![1, 2, 3]));
    }

    #[test]
    fn calendar_uses_500ms_window() {
        let mut cal = Batcher::new(CALENDAR_FLUSH_MS);
        assert_eq!(cal.push(vec![0], 0).unwrap(), None);
        assert_eq!(cal.poll(499).unwrap(), None);
        assert!(cal.poll(500).unwrap().is_some());
    }

    #[test]
    fn sync_messages_round_trip_and_reject_bad_tags() {
        let m = SyncMsg::StateVector(vec![9, 9]);
        assert_eq!(SyncMsg::decode(&m.encode()).unwrap(), m);
        let u = SyncMsg::Update(vec![]);
        assert_eq!(SyncMsg::decode(&u.encode()).unwrap(), u);
        assert!(matches!(
            SyncMsg::decode(&[7, 1]),
            Err(SyncError::UnknownTag(7))
        ));
        assert!(matches!(SyncMsg::decode(&[]), Err(SyncError::Empty)));
    }

    #[test]
    fn invalid_update_bytes_are_rejected() {
        let d = Doc::new();
        assert!(apply_update(&d, &[0xFF, 0xFF, 0xFF]).is_err());
        assert!(diff_since(&d, &[0xFF]).is_err());
    }
}
