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

### Added (documentation and security review, reviewed 2026-12-07)

- Threat model (`docs/threat-model.md`): assets, actors, trust boundaries, controls
  linked to D2, D6, D9, D10, D11 and the approval gate, and residual risks.
- Security review (`docs/security-review.md`): Noise and key lifecycle, vault crypto,
  tpt-cortex, and secrets in logs, URLs and storage, with file and line references.
- Dependency audit (`docs/dependency-audit.md`): cargo-deny, cargo-audit and npm audit
  results, the license check, and the npm Apache-2.0 and MPL-2.0 packages.
- Protocol reference (`docs/protocol.md`), architecture (`docs/architecture.md`),
  install guide (`docs/install.md`), and backup and recovery (`docs/backup-and-recovery.md`).
- Draft 0.2.0 release notes (`docs/release-notes-0.2.0.md`). Not published, not tagged.
- Publishing recommendation (`docs/publishing-plan.md`). Nothing has been published.

### Changed

- Hub PWA: trusted-devices list with Revoke in Settings. Revocation applies on the
  device where it is pressed only.
- Hub PWA: the approval prompt shows the full remote key and warns when a name was used
  with a different key.

### Known issues (open at this snapshot)

- Heartbeat tag mismatch on channel 0: the PWA sends `0x01`, the core and its wasm
  binding use `3`.
- `tpt-cortex` binds `0.0.0.0:9911` by default, which exposes plain HTTP on the LAN.
  Run it with `--bind 127.0.0.1:9911` behind Caddy.
- The hub registration token is static per peer id, so a captured token can be replayed.
  There is no limit on concurrent connections before authentication.
- Only the vault is encrypted at rest. Chat, lists, calendar and album documents are
  plaintext in IndexedDB. Decision D9 needs correcting.
- The vault passphrase strength check is a heuristic. It does not estimate guessing
  resistance. There is no passphrase change flow in the app.
- `cargo deny check` fails on the wasm crate's unversioned path dependency, and reports
  RUSTSEC-2026-0620 (`curve25519-dalek` through `snow`) and RUSTSEC-2026-0215 (`smallstr`
  through `yrs`).
- Not verified on real devices: installing the PWA on phones, camera QR scanning,
  cross-device Yjs sync, and Argon2 timing.
- The crypto code has not had an external review.
