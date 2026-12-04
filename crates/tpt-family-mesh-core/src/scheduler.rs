// SPDX-License-Identifier: MIT OR Apache-2.0
//! Weighted fair queuing across the 16 channels (spec section 4.2).
//!
//! Target shares: channels 0-2 get 60%, channels 3-4 get 30%, and channels
//! 5-15 get 10%. The scheduler is deficit round-robin and work-conserving: a
//! channel with nothing queued gives up its share, so album blobs get the
//! whole link while chat, lists and calendar are idle.
//!
//! Per-channel weights (integers, scaled by 33 so the class totals are exactly
//! 60 : 30 : 10):
//! - channels 0-2: 20 each (660 each, 1980 total)
//! - channels 3-4: 15 each (495 each, 990 total)
//! - channels 5-15: 10/11 each (30 each, 330 total)

use std::collections::VecDeque;

use crate::{FrameError, CHANNEL_COUNT};

/// Bytes of credit added per weight unit each time a channel is visited.
const QUANTUM: u64 = 64;

const WEIGHTS: [u64; CHANNEL_COUNT as usize] = [
    660, 660, 660, // 0-2: critical, chat, vault (60%)
    495, 495, // 3-4: lists, calendar (30%)
    30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, // 5-15: album (10%)
];

/// Deficit round-robin scheduler over encoded frames.
#[derive(Debug, Default)]
pub struct Scheduler {
    queues: [VecDeque<Vec<u8>>; CHANNEL_COUNT as usize],
    deficit: [u64; CHANNEL_COUNT as usize],
    cursor: usize,
    /// True once the channel at `cursor` has received credit for this visit.
    credited: bool,
}

impl Scheduler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one encoded frame for `channel_id`.
    pub fn enqueue(&mut self, channel_id: u8, frame: Vec<u8>) -> Result<(), FrameError> {
        if channel_id >= CHANNEL_COUNT {
            return Err(FrameError::UnknownChannel(channel_id));
        }
        self.queues[channel_id as usize].push_back(frame);
        Ok(())
    }

    /// Take the next frame to put on the wire, with its channel id.
    pub fn next_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        if self.is_empty() {
            return None;
        }
        loop {
            let i = self.cursor;
            if self.queues[i].is_empty() {
                // An idle channel does not bank credit.
                self.deficit[i] = 0;
                self.advance();
                continue;
            }
            if !self.credited {
                // Credit is added once per visit, then the channel keeps
                // sending while its credit covers the next frame.
                self.deficit[i] += WEIGHTS[i] * QUANTUM;
                self.credited = true;
            }
            let size = self.queues[i].front().map_or(0, |f| f.len()) as u64;
            if size <= self.deficit[i] {
                self.deficit[i] -= size;
                // Non-empty was checked above.
                let frame = self.queues[i].pop_front()?;
                return Some((i as u8, frame));
            }
            self.advance();
        }
    }

    fn advance(&mut self) {
        self.cursor = (self.cursor + 1) % CHANNEL_COUNT as usize;
        self.credited = false;
    }

    /// True when no channel has a queued frame.
    pub fn is_empty(&self) -> bool {
        self.queues.iter().all(VecDeque::is_empty)
    }

    /// Number of frames queued on one channel.
    pub fn pending(&self, channel_id: u8) -> usize {
        self.queues
            .get(channel_id as usize)
            .map_or(0, VecDeque::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(size: usize) -> Vec<u8> {
        vec![0; size]
    }

    /// Fill every channel with equal-sized frames, drain a window, and count.
    fn shares(channels: &[u8], frames_each: usize, size: usize, window: usize) -> Vec<usize> {
        let mut s = Scheduler::new();
        for &c in channels {
            for _ in 0..frames_each {
                s.enqueue(c, frame(size)).unwrap();
            }
        }
        let mut counts = vec![0usize; CHANNEL_COUNT as usize];
        for _ in 0..window {
            if let Some((c, f)) = s.next_frame() {
                counts[c as usize] += f.len();
            }
        }
        counts
    }

    #[test]
    fn idle_scheduler_returns_none() {
        let mut s = Scheduler::new();
        assert!(s.is_empty());
        assert_eq!(s.next_frame(), None);
    }

    #[test]
    fn rejects_unknown_channel() {
        let mut s = Scheduler::new();
        assert_eq!(s.enqueue(16, frame(1)), Err(FrameError::UnknownChannel(16)));
    }

    #[test]
    fn preserves_fifo_within_a_channel() {
        let mut s = Scheduler::new();
        for i in 0..5u8 {
            s.enqueue(1, vec![i]).unwrap();
        }
        for i in 0..5u8 {
            assert_eq!(s.next_frame(), Some((1, vec![i])));
        }
    }

    #[test]
    fn class_shares_are_60_30_10_when_all_backlogged() {
        // Equal frame sizes, so the byte counts reflect the weights.
        let all: Vec<u8> = (0..16).collect();
        let counts = shares(&all, 10_000, 100, 40_000);
        let total: usize = counts.iter().sum();
        let class_a: usize = counts[0..3].iter().sum();
        let class_b: usize = counts[3..5].iter().sum();
        let class_c: usize = counts[5..16].iter().sum();
        let pct = |x: usize| x as f64 * 100.0 / total as f64;
        assert!(
            (pct(class_a) - 60.0).abs() < 2.0,
            "A = {:.1}%",
            pct(class_a)
        );
        assert!(
            (pct(class_b) - 30.0).abs() < 2.0,
            "B = {:.1}%",
            pct(class_b)
        );
        assert!(
            (pct(class_c) - 10.0).abs() < 2.0,
            "C = {:.1}%",
            pct(class_c)
        );
    }

    #[test]
    fn album_bursts_to_full_link_when_others_idle() {
        let album: Vec<u8> = (6..16).collect();
        let counts = shares(&album, 500, 1000, 4_000);
        let total: usize = counts.iter().sum();
        assert_eq!(total, 4_000 * 1000, "work-conserving: no idle capacity");
    }

    #[test]
    fn chat_is_not_blocked_by_large_album_frames() {
        // A 60 KB album chunk is queued first. A small chat frame queued after
        // it must still go out within a few scheduling decisions.
        let mut s = Scheduler::new();
        for _ in 0..50 {
            s.enqueue(6, frame(60 * 1024)).unwrap();
        }
        s.enqueue(1, frame(20)).unwrap();
        let mut position = None;
        for step in 0..200 {
            match s.next_frame() {
                Some((1, _)) => {
                    position = Some(step);
                    break;
                }
                Some(_) => {}
                None => break,
            }
        }
        let step = position.expect("chat frame was never sent");
        assert!(step < 10, "chat waited {step} decisions behind album");
    }

    #[test]
    fn large_frame_eventually_sent_even_with_small_quantum_share() {
        // Channel 15 has the smallest weight. Its 60 KB frame must still go out.
        let mut s = Scheduler::new();
        s.enqueue(15, frame(60 * 1024)).unwrap();
        s.enqueue(0, frame(1)).unwrap();
        let mut sent_15 = false;
        while let Some((c, _)) = s.next_frame() {
            if c == 15 {
                sent_15 = true;
            }
        }
        assert!(sent_15);
        assert!(s.is_empty());
    }
}
