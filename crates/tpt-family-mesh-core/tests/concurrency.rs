// SPDX-License-Identifier: MIT OR Apache-2.0
//! Loopback concurrency check: blob channels 6-15 are kept saturated while
//! chat (channel 1) and lists (channel 3) are sent. No network is involved.
//! Sender: Sequencer -> encode -> Scheduler. Receiver: Receiver::accept.
//!
//! "Rounds" are scheduler decisions: one `next_frame` call that returns a
//! frame. A chat frame's wait is the number of frames the scheduler sent
//! between enqueueing it and sending it.

use tpt_family_mesh_core::blob::{chunk_blob, CHUNK_DATA_MAX};
use tpt_family_mesh_core::{encode, Delivered, Receiver, Scheduler, Sequencer};

const BLOB_CHANNELS: std::ops::RangeInclusive<u8> = 6..=15;
/// Blob frames kept queued per blob channel while saturating.
const BLOB_BACKLOG: usize = 8;
/// Scheduler decisions in the saturated phase.
const SATURATED_STEPS: usize = 4_000;
/// Chat is queued every CHAT_EVERY steps; lists every LISTS_EVERY steps.
const CHAT_EVERY: usize = 5;
const LISTS_EVERY: usize = 7;
/// Bound on how many frames the scheduler may send before a chat frame.
/// One full pass over 16 channels can send at most a few blob frames, since
/// each blob channel earns about 1.9 KB of credit per visit against a 60 KB
/// frame.
const MAX_CHAT_WAIT_FRAMES: usize = 16;
const MAX_LISTS_WAIT_FRAMES: usize = 48;

struct Harness {
    seq: Sequencer,
    sched: Scheduler,
    rx: Receiver,
    sent: usize,
    delivered: Vec<Delivered>,
    /// (sequence, frames sent when enqueued) for chat and lists.
    chat_enqueued: Vec<(u32, usize)>,
    lists_enqueued: Vec<(u32, usize)>,
    chat_max_wait: usize,
    lists_max_wait: usize,
    blob_sent: usize,
    blob_id_counter: u8,
}

impl Harness {
    fn new() -> Self {
        Self {
            seq: Sequencer::new(),
            sched: Scheduler::new(),
            rx: Receiver::new(),
            sent: 0,
            delivered: Vec::new(),
            chat_enqueued: Vec::new(),
            lists_enqueued: Vec::new(),
            chat_max_wait: 0,
            lists_max_wait: 0,
            blob_sent: 0,
            blob_id_counter: 0,
        }
    }

    fn enqueue(&mut self, channel: u8, payload: &[u8]) -> u32 {
        let seq = self.seq.next_seq(channel).unwrap();
        let wire = encode(channel, seq, payload).unwrap();
        self.sched.enqueue(channel, wire).unwrap();
        seq
    }

    fn top_up_blobs(&mut self) {
        for ch in BLOB_CHANNELS {
            while self.sched.pending(ch) < BLOB_BACKLOG {
                self.blob_id_counter = self.blob_id_counter.wrapping_add(1);
                let data = vec![self.blob_id_counter; CHUNK_DATA_MAX];
                let chunks = chunk_blob([self.blob_id_counter; 16], &data).unwrap();
                let payload = &chunks[0];
                self.enqueue(ch, payload);
            }
        }
    }

    /// Send one frame over the loopback and deliver it to the receiver.
    fn step(&mut self) -> bool {
        let Some((_, wire)) = self.sched.next_frame() else {
            return false;
        };
        self.sent += 1;
        let out = self.rx.accept(&wire).expect("loopback frame must be valid");
        for d in out {
            match d.channel_id {
                1 => {
                    let (_, at) = self
                        .chat_enqueued
                        .iter()
                        .find(|(s, _)| *s == d.sequence)
                        .copied()
                        .expect("chat delivered but never enqueued");
                    self.chat_max_wait = self.chat_max_wait.max(self.sent - 1 - at);
                }
                3 => {
                    let (_, at) = self
                        .lists_enqueued
                        .iter()
                        .find(|(s, _)| *s == d.sequence)
                        .copied()
                        .expect("lists delivered but never enqueued");
                    self.lists_max_wait = self.lists_max_wait.max(self.sent - 1 - at);
                }
                ch if BLOB_CHANNELS.contains(&ch) => self.blob_sent += 1,
                _ => {}
            }
            self.delivered.push(d);
        }
        true
    }
}

fn assert_in_order(delivered: &[Delivered], channel: u8, expected_count: usize) {
    let seqs: Vec<u32> = delivered
        .iter()
        .filter(|d| d.channel_id == channel)
        .map(|d| d.sequence)
        .collect();
    assert_eq!(seqs.len(), expected_count, "channel {channel} count");
    for (i, s) in seqs.iter().enumerate() {
        assert_eq!(*s as usize, i, "channel {channel} out of order at {i}");
    }
}

#[test]
fn chat_and_lists_flow_under_blob_saturation() {
    let mut h = Harness::new();
    h.top_up_blobs();
    let mut chat_msgs = 0usize;
    let mut list_msgs = 0usize;

    for step in 0..SATURATED_STEPS {
        h.top_up_blobs();
        if step % CHAT_EVERY == 0 {
            let at = h.sent;
            let s = h.enqueue(1, format!("chat {step}").as_bytes());
            h.chat_enqueued.push((s, at));
            chat_msgs += 1;
        }
        if step % LISTS_EVERY == 0 {
            let at = h.sent;
            let s = h.enqueue(3, format!("list {step}").as_bytes());
            h.lists_enqueued.push((s, at));
            list_msgs += 1;
        }
        assert!(h.step(), "scheduler must have work while saturated");
    }

    // Stop refilling and drain everything that is left.
    while h.step() {}

    assert!(h.sched.is_empty());
    assert_in_order(&h.delivered, 1, chat_msgs);
    assert_in_order(&h.delivered, 3, list_msgs);
    assert!(h.blob_sent > 0, "blob channels must have been served");
    assert!(
        h.chat_max_wait <= MAX_CHAT_WAIT_FRAMES,
        "chat waited {} frames behind blobs (bound {MAX_CHAT_WAIT_FRAMES})",
        h.chat_max_wait
    );
    assert!(
        h.lists_max_wait <= MAX_LISTS_WAIT_FRAMES,
        "lists waited {} frames behind blobs (bound {MAX_LISTS_WAIT_FRAMES})",
        h.lists_max_wait
    );
    eprintln!(
        "concurrency: sent={} chat={} (max wait {}) lists={} (max wait {}) blob={}",
        h.sent, chat_msgs, h.chat_max_wait, list_msgs, h.lists_max_wait, h.blob_sent
    );
}

#[test]
fn chat_burst_behind_a_full_blob_backlog_is_not_starved() {
    // A large blob backlog is queued first. A burst of chat messages is queued
    // after it. All of them must still be delivered in order, and the first
    // one must not wait behind the whole backlog.
    let mut h = Harness::new();
    for _ in 0..30 {
        for ch in BLOB_CHANNELS {
            let data = vec![ch; CHUNK_DATA_MAX];
            let chunk = chunk_blob([ch; 16], &data).unwrap().remove(0);
            h.enqueue(ch, &chunk);
        }
    }
    let at = h.sent;
    for i in 0..20 {
        let s = h.enqueue(1, format!("burst {i}").as_bytes());
        h.chat_enqueued.push((s, at));
    }
    while h.step() {}
    assert_in_order(&h.delivered, 1, 20);
    assert!(
        h.chat_max_wait <= MAX_CHAT_WAIT_FRAMES + 20,
        "burst waited {} frames",
        h.chat_max_wait
    );
    // The first chat frame must go out long before the backlog is drained.
    let first_chat_pos = h
        .delivered
        .iter()
        .position(|d| d.channel_id == 1)
        .expect("chat delivered");
    assert!(
        first_chat_pos < 10 * 30 / 2,
        "first chat frame at delivery position {first_chat_pos}"
    );
}
