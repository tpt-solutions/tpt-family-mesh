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

/// Multiplies every iteration count. `TPT_FUZZ_SCALE=50 cargo test` runs a long soak.
fn scale() -> usize {
    std::env::var("TPT_FUZZ_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&s: &usize| s >= 1)
        .unwrap_or(1)
}

#[test]
fn random_bytes_never_panic_frame_and_blob_decoders() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..scale() * ITERATIONS {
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
    for _ in 0..scale() * ITERATIONS {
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
        for _ in 0..scale() * ITERATIONS / 3 {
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

// ---- Extended hardening: mutation of frames, links and SDP, fixed seed ----

use tpt_family_mesh_core::blob::{BlobReceiver, BLOB_ID_LEN};
use tpt_family_mesh_core::presence;
use tpt_family_mesh_core::transfer::MAX_REQUEST_INDICES;
use tpt_family_mesh_core::{encode, Receiver, MAX_PAYLOAD};

const MUTATION_ITERATIONS: usize = 30_000;

/// Apply 1-4 random byte edits, then optionally truncate or extend.
fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut m = base.to_vec();
    let edits = 1 + (rng.next() as usize) % 4;
    for _ in 0..edits {
        if m.is_empty() {
            break;
        }
        let i = (rng.next() as usize) % m.len();
        match rng.next() % 4 {
            0 => m[i] ^= 1 << (rng.next() % 8), // single bit flip
            1 => m[i] = rng.next() as u8,       // byte overwrite
            2 => m[i] = 0xFF,                   // max value, catches length fields
            _ => m[i] = 0,
        }
    }
    match rng.next() % 3 {
        0 => {
            let cut = (rng.next() as usize) % (m.len() + 1);
            m.truncate(cut);
        }
        1 => {
            let extra = (rng.next() as usize) % 32;
            m.extend((0..extra).map(|_| rng.next() as u8));
        }
        _ => {}
    }
    m
}

#[test]
fn length_field_corruption_never_panics_or_overallocates() {
    // Frame header: bytes 5..7 are the payload length. Force every value.
    let mut rng = Rng(0xA5A5_0000_0000_0001);
    let base = encode(4, 77, &vec![1u8; 300]).unwrap();
    for declared in [0u16, 1, 299, 300, 301, 0x7FFF, 0xFFFE, 0xFFFF] {
        let mut m = base.clone();
        m[5..7].copy_from_slice(&declared.to_be_bytes());
        if let Ok(f) = decode(&m) {
            assert!(f.payload.len() <= MAX_PAYLOAD);
        }
    }
    // Blob chunk count and index fields, and retransmit count field.
    let chunk = chunk_blob([9; 16], &vec![3u8; 5000]).unwrap().remove(0);
    let req = RetransmitRequest {
        blob_id: [9; 16],
        missing: vec![1, 2, 3],
    }
    .encode()
    .unwrap();
    for _ in 0..scale() * MUTATION_ITERATIONS {
        let mut c = chunk.clone();
        let off = 16 + (rng.next() as usize) % 8; // index or count word
        c[off] = rng.next() as u8;
        if let Ok(p) = parse_chunk(&c) {
            assert!(p.index < p.count);
        }
        let mut r = req.clone();
        let off = BLOB_ID_LEN + (rng.next() as usize) % 2;
        r[off] = rng.next() as u8;
        if let Ok(parsed) = RetransmitRequest::decode(&r) {
            assert!(parsed.missing.len() <= MAX_REQUEST_INDICES);
        }
    }
}

#[test]
fn mutated_frames_never_panic_and_stay_in_limits() {
    let mut rng = Rng(0x5EED_F00D_0000_0007);
    let bases = [
        encode(1, 10, b"chat message body").unwrap(),
        encode(3, 2, &vec![0xEEu8; 4096]).unwrap(),
        encode(9, 0, &[]).unwrap(),
        encode(0, 1, &presence::encode_heartbeat(5)).unwrap(),
    ];
    for base in &bases {
        for _ in 0..scale() * MUTATION_ITERATIONS / bases.len() {
            let m = mutate(&mut rng, base);
            if let Ok(f) = decode(&m) {
                assert!(f.payload.len() <= MAX_PAYLOAD);
            }
            let _ = demux(&m);
        }
    }
}

#[test]
fn mutated_frames_through_receiver_never_panic() {
    // Ordered and unordered channels both go through the reorder buffer.
    let mut rng = Rng(0xFEED_FACE_CAFE_0001);
    let mut rx = Receiver::new();
    for seq in 0..2_000u32 {
        let ch = (seq % 16) as u8;
        let base = encode(ch, seq, &[seq as u8; 16]).unwrap();
        let m = mutate(&mut rng, &base);
        let _ = rx.accept(&m);
    }
}

#[test]
fn mutated_presence_messages_never_panic() {
    let mut rng = Rng(0x0BAD_C0DE_0000_0003);
    let base = presence::encode_heartbeat(0xDEAD_BEEF);
    for _ in 0..scale() * MUTATION_ITERATIONS {
        let m = mutate(&mut rng, &base);
        if let Ok(seq) = presence::decode_heartbeat(&m) {
            // A valid heartbeat must be exactly the 5-byte form.
            assert_eq!(m.len(), presence::HEARTBEAT_LEN);
            assert_eq!(m[0], presence::TAG_HEARTBEAT);
            assert_eq!(seq, u32::from_be_bytes([m[1], m[2], m[3], m[4]]));
        }
    }
}

#[test]
fn mutated_blob_receiver_never_panics() {
    // Mutated chunks fed to a live receiver: errors are fine, panics are not.
    let mut rng = Rng(0x0DDB_A110_0000_0009);
    let data: Vec<u8> = (0..3000).map(|i| i as u8).collect();
    let chunks = chunk_blob([4; 16], &data).unwrap();
    let first = parse_chunk(&chunks[0]).unwrap();
    let mut rx = BlobReceiver::new(&first, 0).unwrap();
    for _ in 0..scale() * MUTATION_ITERATIONS / 3 {
        let idx = (rng.next() as usize) % chunks.len();
        let m = mutate(&mut rng, &chunks[idx]);
        if let Ok(c) = parse_chunk(&m) {
            let _ = rx.accept(&c, 1);
        }
    }
    let _ = rx.finish(&[0; 32]);
}

#[test]
fn mutated_magic_links_return_err_or_valid_sdp() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let sdp = "v=0\r\no=- 1 1 IN IP4 192.168.1.5\r\ns=-\r\nt=0 0\r\n\
               a=group:BUNDLE 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n\
               c=IN IP4 192.168.1.5\r\na=candidate:1 1 udp 2122260223 192.168.1.5 9 typ host\r\n";
    let link =
        magic_link::encode("http://192.168.1.5:8787/", magic_link::SdpKind::Offer, sdp).unwrap();
    let payload = link.split_once("#join=").unwrap().1.to_string();
    let bytes = payload.as_bytes().to_vec();
    for _ in 0..scale() * MUTATION_ITERATIONS {
        let m = mutate(&mut rng, &bytes);
        // Base64url only; keep the mutation printable so it reaches the decoder.
        let text: String = m.iter().map(|b| char::from(b'-' + (b % 75))).collect();
        if let Ok(d) = magic_link::decode_payload(&text) {
            assert!(magic_link::validate_sdp(&d.sdp).is_ok());
        }
        if let Ok(d) = magic_link::decode(&format!("http://h/#join={text}")) {
            assert!(magic_link::validate_sdp(&d.sdp).is_ok());
        }
    }
    let ok = magic_link::decode(&link).unwrap();
    assert_eq!(ok.kind, magic_link::SdpKind::Offer);
}

#[test]
fn mutated_sdp_is_accepted_only_when_well_formed() {
    let mut rng = Rng(0x7777_1111_2222_3333);
    let base = "v=0\r\ns=-\r\nt=0 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
    for _ in 0..scale() * MUTATION_ITERATIONS {
        let m = mutate(&mut rng, base.as_bytes());
        let text = String::from_utf8_lossy(&m).into_owned();
        if magic_link::validate_sdp(&text).is_ok() {
            // Any accepted SDP must be encodable and decodable without loss.
            let link = magic_link::encode("http://h", magic_link::SdpKind::Answer, &text)
                .expect("validated SDP must encode");
            let back = magic_link::decode(&link).unwrap();
            assert_eq!(back.sdp, text);
        }
    }
}
