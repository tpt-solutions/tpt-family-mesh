# tpt-family-mesh 0.2.0: release notes

**DRAFT. Not published. No tag, no release date, no artifacts.** Written 2026-12-07 from
the working tree. The owner decides when, and whether, 0.2.0 is released. See
`docs/publishing-plan.md` for the steps and the blockers.

## Summary

0.2.0 is the first version of the family mesh: a private peer-to-peer mesh for family
apps, with a signaling server on the home network and a Hub PWA. It is not a finished
product. Several features are present in code but unverified on real devices, and some
security items are open. Read the known issues below before installing it.

## What is in this version

**Core (Rust, `tpt-family-mesh-core`)**

- Frame format: 7-byte header, 16 channels, 60 KiB maximum payload
  (`docs/protocol.md`, section 1).
- Weighted fair scheduler: 60/30/10 shares, work-conserving.
- Per-channel ordering, blob chunking with a missing-chunk bitmap, SHA-256 check,
  retransmit requests, stale-transfer cleanup.
- Yjs sync through `yrs` 0.18: state vectors, diffs, and batching at 0, 50 and 500 ms.
- Noise XX (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) with pinned static keys.
- Vault crypto: Argon2id key derivation with a per-vault salt, and XChaCha20-Poly1305
  with a random nonce per message.
- Passphrase strength heuristic.
- Magic Link codec with size and decompression limits.
- Channel-0 heartbeat tracker (see known issue 1 about its tag).

**Wasm (`tpt-family-mesh-wasm`)**

- `wasm-bindgen` exports for the functions above (`docs/architecture.md`, "Where
  WebAssembly is used").

**Hub Mode server (`tpt-cortex`)**

- WebSocket signaling at `/mesh`, with registration by HMAC token, peer lists, and
  relay of SDP and ICE. Health at `/health`.
- Serves the PWA build from a folder. Announces itself over mDNS (can be turned off).
- Plain HTTP. TLS comes from a reverse proxy, with an example Caddyfile (decision D2).

**Hub PWA (`apps/hub`)**

- Device identity, approval of new devices by key, Hub Mode and P2P Mode (Magic Link
  invites, QR code display, camera scanning).
- Trusted-devices list with Revoke, in Settings.
- Yjs documents for chat, lists, calendar, album metadata and the vault, with local
  persistence in IndexedDB.
- Vault setup and unlock, with auto-lock after 5 minutes.
- Content Security Policy in the page and in the Caddy example.

**Documentation**

- `docs/install.md`, `docs/architecture.md`, `docs/protocol.md`,
  `docs/threat-model.md`, `docs/security-review.md`, `docs/dependency-audit.md`,
  `docs/backup-and-recovery.md`.

## Known issues

These are open at this snapshot. Each one has a finding in `docs/security-review.md`.

1. **Heartbeat tag mismatch (X1).** The PWA sends channel-0 heartbeats with tag `0x01`.
   The core and its wasm binding use tag `3`, and reject `0x01`. Presence across the two
   sides will not work until one value is chosen.
2. **Default bind is all interfaces (C1).** `tpt-cortex` binds `0.0.0.0:9911` unless told
   otherwise, which exposes plain HTTP on the LAN. Use `--bind 127.0.0.1:9911` with Caddy
   (`docs/install.md`).
3. **Replayable hub token (C2).** The registration token has no nonce.
4. **No connection cap before authentication (C3).**
5. **Revocation is per device (N4).** Revoke a lost device on every other device.
6. **Plaintext family documents at rest (S6).** Only the vault is encrypted at rest.
   Decision D9 states otherwise and needs correcting.
7. **Passphrase strength is a heuristic (V2).** "Strong" does not measure guessing
   resistance.
8. **No passphrase change or fresh-vault flow in the app (`docs/backup-and-recovery.md`,
   section 5).**
9. **Unverified on devices.** Installing the PWA on phones, QR scanning with a camera,
   Argon2 timing on a phone, and cross-device Yjs sync have not been tested on real
   hardware.
10. **Not externally reviewed.** The crypto code has not had an external review (todo
    Phase 11).
11. **Dependency advisories.** `curve25519-dalek` 4.1.3 through `snow` (RUSTSEC-2026-0620),
    and `smallstr` 0.3.1 through `yrs` (RUSTSEC-2026-0215, unmaintained). The first is
    not reachable in the wasm build, per `docs/dependency-audit.md`.
12. **cargo-deny fails on the wasm path dependency (X2).** The dependency needs a version.
    This blocks the `bans` check in CI.

## Upgrade notes

None. This is the first release.

## Security

- Read `docs/threat-model.md` before deciding what to put on the mesh.
- The vault's security depends on the passphrase. A lost passphrase means lost vault
  data, and there is no recovery (`docs/backup-and-recovery.md`, section 5).
- Rotate the family key if a device that held it is lost (`docs/backup-and-recovery.md`,
  section 4).

## Licensing

Outbound: `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`). Inbound Rust
dependencies are checked against `deny.toml`, and the dual-licensed ones are used under
their MIT option. The audit at review time found no ring, openssl, aws-lc, or
Apache-2.0-only crate in the shipped graph. Details: `docs/dependency-audit.md`.

## Not included

- No TURN relay. Decision D3.
- No internet hosting. The design is local-only (`todo.md`).
- No Home Assistant add-on.
- Full micro-app behaviour. Chat, lists, calendar, album and vault have screens and
  data code, but their behaviour across real devices is not verified (todo Phases 8
  and 10).

## Checksums and artifacts

None yet. Nothing has been built for release.
