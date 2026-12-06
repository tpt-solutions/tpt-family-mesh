# Changelog

All notable changes to this project are recorded here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- Repository licensing: `LICENSE-MIT`, `LICENSE-APACHE`, `deny.toml`, and
  `docs/licensing.md` (policy and dependency audit).
- Cargo workspace with `tpt-family-mesh-core` and `tpt-family-mesh-wasm`.
- Frame format (`channel_id`, `sequence`, `payload_length`, `payload`) with a
  60 KiB payload limit, the 16-channel map, and the demultiplexer.
- Unit tests for framing edge cases (zero-length, max-length, truncated,
  trailing bytes, bad channel id).
- CI workflow: fmt, clippy (deny warnings), tests, wasm build, cargo-deny.

### Changed

- `spec.txt` corrected: 16 channels (not 10), 60 KB frame limit, per-app salt
  replaced by a random per-vault salt, MIT clause notes for dual-licensed
  crates, `pako-sys` and `webrtc-rs` removed from the wasm crate list.

### Added (core, second batch)

- Weighted fair queuing scheduler (60/30/10 class shares, work-conserving).
- Per-channel sequencing: `Sequencer` on send, `Receiver` with reordering for
  ordered channels and immediate delivery for unordered ones.
- Blob chunking with `blob_id` and `chunk_index`, `BlobReceiver` with a missing
  chunk bitmap, resumable state, staleness check, and SHA-256 verification.
- Vault crypto: Argon2id key derivation (per-vault salt), XChaCha20-Poly1305
  seal/open with a random nonce per message, and a zeroing key type.
- Noise XX handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) with `PeerTrust`
  pinning. Untrusted remote keys are rejected.

### Added (core, third batch)

- Yjs sync with `yrs` 0.18: state vectors, missing-update diffs, a `Batcher`
  with the 50/500/0 ms flush windows, and `SyncMsg` framing.
- Multi-frame transfer for far-behind peers: sync diffs split into blob chunks.
- Retransmit requests (`RetransmitRequest`), and `BlobTable` with timeout sweeps.
- Passphrase strength heuristic and passphrase change (`reencrypt_all`).
- P2P Magic Link codec (`magic_link`): deflate + base64url, SDP validation,
  size limits, and a decompression-bomb guard.
- Decoder smoke tests (fixed seed, no panics on random or mutated input).
