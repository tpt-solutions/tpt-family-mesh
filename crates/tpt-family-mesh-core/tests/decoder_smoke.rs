// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deterministic smoke test: every decoder that reads untrusted bytes must
//! return an error, not panic, on random or mutated input. This is not
//! coverage-guided fuzzing. It runs a fixed seed so failures reproduce.

use tpt_family_mesh_core::blob::{chunk_blob, parse_chunk};
use tpt_family_mesh_core::magic_link;
use tpt_family_mesh_core::sync::SyncMsg;
use tpt_family_mesh_core::transfer::RetransmitRequest;
use tpt_family_mesh_core::{decode, demux};

/// xorshift64*, fixed seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn bytes(&mut self, max_len: usize) -> Vec<u8> {
        let len = (self.next() as usize) % (max_len + 1);
        (0..len).map(|_| self.next() as u8).collect()
    }
}

const ITERATIONS: usize = 20_000;

#[test]
fn random_bytes_never_panic_frame_and_blob_decoders() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..ITERATIONS {
        let input = rng.bytes(200);
        let _ = decode(&input);
        let _ = demux(&input);
        let _ = parse_chunk(&input);
        let _ = RetransmitRequest::decode(&input);
        let _ = SyncMsg::decode(&input);
    }
}

#[test]
fn random_text_never_panics_magic_link_decoder() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..ITERATIONS {
        let bytes = rng.bytes(120);
        let text: String = bytes.iter().map(|b| char::from(b'!' + (b % 90))).collect();
        let _ = magic_link::decode_payload(&text);
        let _ = magic_link::decode(&format!("https://a.local/#join={text}"));
    }
}

#[test]
fn mutated_valid_inputs_never_panic() {
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let valid_chunk = chunk_blob([1; 16], &vec![7u8; 1000]).unwrap().remove(0);
    let valid_frame = tpt_family_mesh_core::encode(3, 9, b"payload").unwrap();
    let valid_req = RetransmitRequest {
        blob_id: [2; 16],
        missing: vec![1, 2, 3],
    }
    .encode()
    .unwrap();
    for base in [valid_chunk, valid_frame, valid_req] {
        for _ in 0..ITERATIONS / 3 {
            let mut m = base.clone();
            let flips = 1 + (rng.next() as usize) % 4;
            for _ in 0..flips {
                if m.is_empty() {
                    break;
                }
                let i = (rng.next() as usize) % m.len();
                m[i] = rng.next() as u8;
            }
            let cut = (rng.next() as usize) % (m.len() + 1);
            m.truncate(cut);
            let _ = decode(&m);
            let _ = parse_chunk(&m);
            let _ = RetransmitRequest::decode(&m);
        }
    }
}
