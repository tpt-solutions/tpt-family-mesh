// SPDX-License-Identifier: MIT OR Apache-2.0
//! Browser-side concurrency check. Runs headless under wasm-bindgen-test:
//! `wasm-pack test --headless --chrome` from this crate.
//!
//! Same shape as the native loopback test: blob channels 6-15 stay saturated
//! while chat (channel 1) and lists (channel 3) are sent through the wasm
//! `Scheduler`. Every chat and list message must arrive in order, and chat
//! must not wait behind the blob backlog.

#![cfg(target_arch = "wasm32")]

use tpt_family_mesh_wasm::{BlobReceiver, BlobSender, PresenceTracker, Scheduler};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const CHUNK: usize = 60 * 1024 - 24;

fn encoded(channel: u8, seq: u32, payload: &[u8]) -> Vec<u8> {
    tpt_family_mesh_core::encode(channel, seq, payload).unwrap()
}

#[wasm_bindgen_test]
fn chat_and_lists_flow_under_blob_saturation_in_browser() {
    let mut sched = Scheduler::new();
    let mut seq = [0u32; 16];
    let mut blob_counter = 0u8;
    let mut expected_chat = Vec::new();
    let mut expected_lists = Vec::new();
    let mut got_chat = Vec::new();
    let mut got_lists = Vec::new();
    let mut chat_max_wait = 0usize;
    let mut sent = 0usize;
    let mut chat_enqueued_at = std::collections::HashMap::new();

    let top_up = |sched: &mut Scheduler, seq: &mut [u32; 16], counter: &mut u8| {
        for ch in 6u8..=15 {
            while sched.pending(ch) < 8 {
                *counter = counter.wrapping_add(1);
                let chunk = BlobSender::new(&[*counter; 16], &vec![*counter; CHUNK]).unwrap();
                let payload = chunk.chunk(0).unwrap();
                let s = seq[ch as usize];
                seq[ch as usize] += 1;
                sched.enqueue(ch, &encoded(ch, s, &payload)).unwrap();
            }
        }
    };

    for step in 0..1500usize {
        top_up(&mut sched, &mut seq, &mut blob_counter);
        if step % 5 == 0 {
            let s = seq[1];
            seq[1] += 1;
            sched
                .enqueue(1, &encoded(1, s, format!("chat {step}").as_bytes()))
                .unwrap();
            expected_chat.push(s);
            chat_enqueued_at.insert(s, sent);
        }
        if step % 7 == 0 {
            let s = seq[3];
            seq[3] += 1;
            sched.enqueue(3, &encoded(3, s, b"list")).unwrap();
            expected_lists.push(s);
        }
        let (channel, bytes) = pop(&mut sched).expect("saturated scheduler has work");
        sent += 1;
        let decoded = tpt_family_mesh_core::decode(&bytes).unwrap();
        assert_eq!(decoded.channel_id, channel);
        match channel {
            1 => {
                let at = chat_enqueued_at[&decoded.sequence];
                chat_max_wait = chat_max_wait.max(sent - 1 - at);
                got_chat.push(decoded.sequence);
            }
            3 => got_lists.push(decoded.sequence),
            _ => {}
        }
    }
    while let Some((channel, bytes)) = pop(&mut sched) {
        let decoded = tpt_family_mesh_core::decode(&bytes).unwrap();
        match channel {
            1 => got_chat.push(decoded.sequence),
            3 => got_lists.push(decoded.sequence),
            _ => {}
        }
    }
    assert_eq!(got_chat, expected_chat, "chat in order, none lost");
    assert_eq!(got_lists, expected_lists, "lists in order, none lost");
    assert!(chat_max_wait <= 16, "chat waited {chat_max_wait} frames");
}

#[wasm_bindgen_test]
fn blob_round_trip_through_wasm_api() {
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let id = [5u8; 16];
    let sender = BlobSender::new(&id, &data).unwrap();
    let mut rx = BlobReceiver::new(10_000.0);
    let n = sender.chunk_count();
    assert!(n > 1);
    for i in (0..n as u32).rev() {
        let status = rx.accept_payload(&sender.chunk(i).unwrap(), 1.0).unwrap();
        if i == 0 {
            assert_eq!(status, "complete");
        } else {
            assert_eq!(status, "partial");
        }
    }
    let hash = sha256(&data);
    assert_eq!(rx.finish(&id, &hash).unwrap(), data);
}

#[wasm_bindgen_test]
fn presence_uses_injected_clock() {
    let mut t = PresenceTracker::new(Some(1_000.0));
    assert!(t.on_heartbeat("peer", 0, 0.0));
    assert!(!t.on_heartbeat("peer", 1, 500.0));
    assert!(t.poll(1_400.0).is_empty());
    assert_eq!(t.poll(1_500.0), vec!["peer".to_string()]);
}

/// Read one `{ channelId, frame }` object from the wasm scheduler.
fn pop(sched: &mut Scheduler) -> Option<(u8, Vec<u8>)> {
    let v = sched.next_frame();
    if v.is_undefined() {
        return None;
    }
    let channel = js_sys::Reflect::get(&v, &"channelId".into())
        .unwrap()
        .as_f64()
        .unwrap() as u8;
    let frame = js_sys::Reflect::get(&v, &"frame".into()).unwrap();
    Some((channel, js_sys::Uint8Array::new(&frame).to_vec()))
}

fn sha256(data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).to_vec()
}
