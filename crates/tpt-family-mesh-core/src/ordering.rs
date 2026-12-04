// SPDX-License-Identifier: MIT OR Apache-2.0
//! Per-channel sequence numbers and in-order delivery (spec section 3.2).
//!
//! The sender stamps each frame with the next sequence number for its channel.
//! The receiver delivers frames from ordered channels strictly in sequence,
//! holding early arrivals until the gap is filled. Unordered channels deliver
//! immediately. Sequence numbers are u32 and compared without wraparound, so a
//! channel stops being usable after 2^32 - 1 frames. A session is far shorter
//! than that. Reconnecting starts a fresh receiver.

use std::collections::BTreeMap;

use crate::{decode, route, FrameError, CHANNEL_COUNT};

/// Upper bound on frames held waiting for a gap on one channel.
pub const MAX_PENDING: usize = 1024;

/// Assigns sequence numbers on the send side.
#[derive(Debug, Default)]
pub struct Sequencer {
    next: [u32; CHANNEL_COUNT as usize],
}

impl Sequencer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The sequence number for the next frame on `channel_id`.
    pub fn next_seq(&mut self, channel_id: u8) -> Result<u32, FrameError> {
        let slot = self
            .next
            .get_mut(channel_id as usize)
            .ok_or(FrameError::UnknownChannel(channel_id))?;
        let seq = *slot;
        *slot = slot.wrapping_add(1);
        Ok(seq)
    }
}

/// A frame released to the application, in order for ordered channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivered {
    pub channel_id: u8,
    pub sequence: u32,
    pub payload: Vec<u8>,
}

/// Errors from the receive side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    Frame(FrameError),
    /// Too many frames are waiting behind a gap on one channel.
    ReorderOverflow(u8),
}

impl From<FrameError> for RecvError {
    fn from(e: FrameError) -> Self {
        RecvError::Frame(e)
    }
}

/// Reorder state for one ordered channel.
#[derive(Debug, Default)]
struct Reorder {
    expected: u32,
    pending: BTreeMap<u32, Vec<u8>>,
}

/// Receives raw frames, validates them, and releases them in order.
#[derive(Debug, Default)]
pub struct Receiver {
    reorder: [Reorder; CHANNEL_COUNT as usize],
}

impl Receiver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Accept one wire frame and return every frame it makes deliverable.
    /// Duplicates and frames older than the delivery point are dropped.
    pub fn accept(&mut self, bytes: &[u8]) -> Result<Vec<Delivered>, RecvError> {
        let frame = decode(bytes)?;
        let spec = route(frame.channel_id)?;
        let channel = frame.channel_id;
        let mut out = Vec::new();

        if !spec.ordered {
            out.push(Delivered {
                channel_id: channel,
                sequence: frame.sequence,
                payload: frame.payload.to_vec(),
            });
            return Ok(out);
        }

        let state = &mut self.reorder[channel as usize];
        if frame.sequence < state.expected || state.pending.contains_key(&frame.sequence) {
            return Ok(out);
        }
        if frame.sequence != state.expected {
            if state.pending.len() >= MAX_PENDING {
                return Err(RecvError::ReorderOverflow(channel));
            }
            state.pending.insert(frame.sequence, frame.payload.to_vec());
            return Ok(out);
        }

        // In-order frame: deliver it, then drain whatever it unblocked.
        out.push(Delivered {
            channel_id: channel,
            sequence: frame.sequence,
            payload: frame.payload.to_vec(),
        });
        state.expected = state.expected.wrapping_add(1);
        while let Some(payload) = state.pending.remove(&state.expected) {
            out.push(Delivered {
                channel_id: channel,
                sequence: state.expected,
                payload,
            });
            state.expected = state.expected.wrapping_add(1);
        }
        Ok(out)
    }

    /// Frames buffered behind a gap on one channel.
    pub fn pending(&self, channel_id: u8) -> usize {
        self.reorder
            .get(channel_id as usize)
            .map_or(0, |r| r.pending.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;

    fn wire(channel: u8, seq: u32, payload: &[u8]) -> Vec<u8> {
        encode(channel, seq, payload).unwrap()
    }

    #[test]
    fn sequencer_counts_per_channel() {
        let mut s = Sequencer::new();
        assert_eq!(s.next_seq(1).unwrap(), 0);
        assert_eq!(s.next_seq(1).unwrap(), 1);
        assert_eq!(s.next_seq(3).unwrap(), 0);
        assert_eq!(s.next_seq(16), Err(FrameError::UnknownChannel(16)));
    }

    #[test]
    fn in_order_frames_deliver_immediately() {
        let mut r = Receiver::new();
        let a = r.accept(&wire(1, 0, b"a")).unwrap();
        let b = r.accept(&wire(1, 1, b"b")).unwrap();
        assert_eq!(a[0].payload, b"a");
        assert_eq!(b[0].payload, b"b");
    }

    #[test]
    fn out_of_order_frames_are_held_then_released_in_order() {
        let mut r = Receiver::new();
        assert!(r.accept(&wire(1, 2, b"c")).unwrap().is_empty());
        assert!(r.accept(&wire(1, 1, b"b")).unwrap().is_empty());
        assert_eq!(r.pending(1), 2);
        let out = r.accept(&wire(1, 0, b"a")).unwrap();
        let payloads: Vec<&[u8]> = out.iter().map(|d| d.payload.as_slice()).collect();
        assert_eq!(payloads, vec![b"a".as_slice(), b"b", b"c"]);
        assert_eq!(
            out.iter().map(|d| d.sequence).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(r.pending(1), 0);
    }

    #[test]
    fn duplicates_are_dropped() {
        let mut r = Receiver::new();
        r.accept(&wire(1, 0, b"a")).unwrap();
        assert!(r.accept(&wire(1, 0, b"a")).unwrap().is_empty());
        assert!(r.accept(&wire(1, 3, b"d")).unwrap().is_empty());
        assert!(r.accept(&wire(1, 3, b"d")).unwrap().is_empty());
        assert_eq!(r.pending(1), 1);
    }

    #[test]
    fn unordered_channel_delivers_without_waiting() {
        let mut r = Receiver::new();
        let out = r.accept(&wire(6, 5, b"chunk")).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].sequence, 5);
    }

    #[test]
    fn channels_do_not_block_each_other() {
        let mut r = Receiver::new();
        // Chat seq 0 is missing. Lists must still flow.
        assert!(r.accept(&wire(1, 1, b"x")).unwrap().is_empty());
        let lists = r.accept(&wire(3, 0, b"l")).unwrap();
        assert_eq!(lists[0].payload, b"l");
    }

    #[test]
    fn overflow_is_reported() {
        let mut r = Receiver::new();
        for seq in 1..=MAX_PENDING as u32 {
            r.accept(&wire(2, seq, b"")).unwrap();
        }
        assert_eq!(
            r.accept(&wire(2, MAX_PENDING as u32 + 1, b"")),
            Err(RecvError::ReorderOverflow(2))
        );
    }

    #[test]
    fn bad_frames_are_rejected() {
        let mut r = Receiver::new();
        assert_eq!(
            r.accept(&[16, 0, 0, 0, 0, 0, 0]),
            Err(RecvError::Frame(FrameError::UnknownChannel(16)))
        );
        assert_eq!(
            r.accept(&[1, 0]),
            Err(RecvError::Frame(FrameError::Truncated))
        );
    }
}
