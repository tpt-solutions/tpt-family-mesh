# Performance and load notes

These are **native numbers from the development machine** (Windows 11, release
build for the timed runs, `cargo test --release`). They are not phone numbers.
Phones run the wasm build in a browser, which is slower and has different
memory limits. Browser timings are not measured here.

Reproduce:

```text
cargo test --release -p tpt-family-mesh-core --test load -- --ignored --nocapture
cargo test -p tpt-family-mesh-core --test load            # quick variants
```

## Frame encode and decode

Frames of 64 B, 1 KiB and 60 KiB (the `MAX_PAYLOAD` limit).

| Payload | Encode | Decode |
|---|---|---|
| 64 B | ~760 MiB/s (~12.4 M frames/s) | ~7.9 GiB/s (header only) |
| 1 KiB | ~2.3 GiB/s (~2.4 M frames/s) | ~59 GiB/s (header only) |
| 60 KiB | ~2.2 GiB/s (~37 K frames/s) | not meaningful (see below) |

Decode is zero-copy: it validates the 7-byte header and borrows the payload.
The figures above therefore measure header validation, not payload copying, and
the optimiser can make them look very large. The `Delivered` path in
`ordering::Receiver` does copy the payload. Those costs are not measured yet.

## Chat latency under saturation

Scenario: blob channels 6-15 are kept saturated (8 queued 60 KiB chunks each),
while chat (channel 1) is queued every 5th scheduler step and lists (channel 3)
every 7th. "Wait" counts scheduler decisions (frames sent) between enqueueing
a chat frame and its delivery.

| Run | Frames sent | Max chat wait |
|---|---|---|
| Integration test (`tests/concurrency.rs`) | 4,082 | 9 frames (bound: 16) |
| Release measurement (20,000 steps) | 20,000 | 9 frames |

Max list wait in the concurrency test was 12 frames (bound: 48).

Each blob channel earns about 1.9 KB of deficit per scheduler visit, so a
60 KiB chunk takes many visits to send. Chat has enough credit per visit that a
20-byte message goes out within one pass over the 16 channels.

## Vault key derivation (Argon2id)

Current parameters, unchanged: 19 MiB memory, 2 passes, 1 lane, 32-byte key.

- Release, native: **~28 ms per key** (mean over 10 derivations).

Expect a phone wasm build to be several times slower. This has not been
measured, and the parameters were not changed. The Phase 7 timing note in
`vault.rs` still applies.

## Blob chunking

- 5 MiB photo: 86 frames, chunked in ~3.8 ms (release, native).

## Browser (wasm) concurrency check

`crates/tpt-family-mesh-wasm/tests/web.rs` runs the same saturation scenario in
headless Chrome via `wasm-pack test --headless --chrome`. Chat and lists arrive
in order with none lost, and chat max wait stays within the bound of 16 frames.
The run passed on the first attempt (3/3 browser tests), using the chromedriver
that wasm-pack fetched for Chrome 158.

## Fuzz-style hardening

`crates/tpt-family-mesh-core/tests/decoder_smoke.rs` runs fixed-seed mutation
(bit flips, byte overwrites, 0xFF in length fields, truncation, extension) over
frames, blob chunks, retransmit requests, heartbeats, magic-link payloads and
SDP text. It takes about 0.3 s in debug.

**cargo-fuzz was not run.** It needs nightly and a libFuzzer setup. This is a
deterministic smoke test, not coverage-guided fuzzing.
