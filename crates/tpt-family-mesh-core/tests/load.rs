// SPDX-License-Identifier: MIT OR Apache-2.0
//! Load and timing checks. The quick variants run in every `cargo test`. The
//! `#[ignore]` variants are for measurement:
//!
//! ```text
//! cargo test --release -p tpt-family-mesh-core --test load -- --ignored --nocapture
//! ```
//!
//! Numbers are recorded in docs/performance.md. They are native numbers from
//! the development machine, not phone numbers.

use std::time::{Duration, Instant};

use tpt_family_mesh_core::blob::{chunk_blob, CHUNK_DATA_MAX};
use tpt_family_mesh_core::{decode, encode, Receiver, Scheduler, Sequencer, MAX_PAYLOAD};

/// Encode then decode `count` frames of `size` bytes. Returns (encode, decode).
fn frame_round(count: usize, size: usize) -> (Duration, Duration) {
    let payload = vec![0x5Au8; size];
    let mut wires = Vec::with_capacity(count);
    let t = Instant::now();
    for i in 0..count {
        wires.push(encode((i % 6) as u8 + 6, i as u32, &payload).unwrap());
    }
    let enc = t.elapsed();
    let t = Instant::now();
    let mut total = 0usize;
    for w in &wires {
        total += decode(w).unwrap().payload.len();
    }
    let dec = t.elapsed();
    assert_eq!(total, count * size);
    (enc, dec)
}

/// Saturate blob channels, send chat and lists, and return the largest number
/// of frames a chat frame waited, plus the number of scheduler decisions.
fn chat_latency_under_saturation(steps: usize) -> (usize, usize) {
    let mut seq = Sequencer::new();
    let mut sched = Scheduler::new();
    let mut rx = Receiver::new();
    let mut sent = 0usize;
    let mut chat_at = std::collections::HashMap::new();
    let mut max_wait = 0usize;
    let mut blob_counter = 0u8;

    let top_up = |sched: &mut Scheduler, seq: &mut Sequencer, counter: &mut u8| {
        for ch in 6u8..=15 {
            while sched.pending(ch) < 8 {
                *counter = counter.wrapping_add(1);
                let data = vec![*counter; CHUNK_DATA_MAX];
                let payload = chunk_blob([*counter; 16], &data).unwrap().remove(0);
                let s = seq.next_seq(ch).unwrap();
                sched.enqueue(ch, encode(ch, s, &payload).unwrap()).unwrap();
            }
        }
    };

    for step in 0..steps {
        top_up(&mut sched, &mut seq, &mut blob_counter);
        if step % 5 == 0 {
            let s = seq.next_seq(1).unwrap();
            sched.enqueue(1, encode(1, s, b"chat").unwrap()).unwrap();
            chat_at.insert(s, sent);
        }
        if step % 7 == 0 {
            let s = seq.next_seq(3).unwrap();
            sched.enqueue(3, encode(3, s, b"list").unwrap()).unwrap();
        }
        let (_, wire) = sched.next_frame().expect("saturated");
        sent += 1;
        for d in rx.accept(&wire).unwrap() {
            if d.channel_id == 1 {
                let at = chat_at[&d.sequence];
                max_wait = max_wait.max(sent - 1 - at);
            }
        }
    }
    (max_wait, sent)
}

#[test]
fn quick_frame_throughput_sanity() {
    let (enc, dec) = frame_round(2_000, 1_024);
    // Generous bound: this only catches accidental quadratic behaviour.
    assert!(enc < Duration::from_secs(20));
    assert!(dec < Duration::from_secs(20));
}

#[test]
fn quick_chat_latency_under_saturation() {
    let (max_wait, _) = chat_latency_under_saturation(600);
    assert!(max_wait <= 16, "chat waited {max_wait} frames");
}

#[test]
#[ignore = "measurement; run with --release --ignored --nocapture"]
fn measure_frame_encode_decode_throughput() {
    for &size in &[64usize, 1_024, MAX_PAYLOAD] {
        let count = if size == MAX_PAYLOAD { 20_000 } else { 200_000 };
        let (enc, dec) = frame_round(count, size);
        let mb = (count * size) as f64 / (1024.0 * 1024.0);
        println!(
            "frames size={size:>6} count={count:>7}: encode {:>8.1} MiB/s ({:>9.0} frames/s), \
             decode {:>8.1} MiB/s ({:>9.0} frames/s)",
            mb / enc.as_secs_f64(),
            count as f64 / enc.as_secs_f64(),
            mb / dec.as_secs_f64(),
            count as f64 / dec.as_secs_f64(),
        );
    }
}

#[test]
#[ignore = "measurement; run with --release --ignored --nocapture"]
fn measure_chat_latency_under_saturation() {
    let (max_wait, sent) = chat_latency_under_saturation(20_000);
    println!("chat max wait under saturation: {max_wait} scheduler frames (over {sent} sent)");
}

#[test]
#[ignore = "measurement; run with --release --ignored --nocapture"]
fn measure_vault_key_derivation() {
    use tpt_family_mesh_core::vault::{derive_key, SALT_LEN};
    let salt = [0x11u8; SALT_LEN];
    let runs = 10;
    let t = Instant::now();
    for i in 0..runs {
        let pass = format!("passphrase-{i}");
        let _key = derive_key(pass.as_bytes(), &salt).unwrap();
    }
    let per = t.elapsed() / runs;
    println!("argon2id derive (current params): {per:?} per key over {runs} runs");
}

#[test]
#[ignore = "measurement; run with --release --ignored --nocapture"]
fn measure_blob_chunking() {
    let data = vec![7u8; 5 * 1024 * 1024];
    let t = Instant::now();
    let chunks = chunk_blob([1; 16], &data).unwrap();
    println!(
        "chunk 5 MiB into {} frames: {:?}",
        chunks.len(),
        t.elapsed()
    );
}
