# Decisions log

Each decision records the question, what was chosen, and why. Where a choice
departs from `spec.txt`, the spec is the place to check the reason.

## D1. Copyright holder (2026-12-04)

Copyright holder is **TPT Solutions**. Used in `LICENSE-MIT`.

## D2. TLS for tpt-cortex: reverse proxy, not in-process (2026-12-04)

**Spec says:** tpt-cortex serves `wss://` on port 9911 with a trusted LAN certificate.

**Chosen:** tpt-cortex serves plain HTTP and WebSocket (`ws://`) on its bind
address. A reverse proxy in front terminates TLS. Caddy is recommended. It runs
as a separate program and is not a crate dependency.

**Why:** every in-process Rust TLS stack fails the license policy.
- `rustls` with `ring`: `ring` is `Apache-2.0 AND ISC`, and the Apache half is denied.
- `rustls` with `aws-lc-rs`: `aws-lc-sys` is `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND ...`.
  The unconditional `Apache-2.0` term cannot be avoided by picking a clause.
- `native-tls` on Linux: the `openssl` crate is `Apache-2.0` alone, which is denied.
- `rustls-rustcrypto` is pure Rust, but it is pre-release (0.1.0-pre.0), and
  `rustls-webpki` still pulls in `ring` by default.

**Consequence:** the PWA is served over `https://` and signals over `wss://`
through the proxy. Plain `http://localhost` is a secure context, so local
development and E2E tests do not need the proxy. The example is
`deploy/Caddyfile.example`. It also sets the security headers, including
`frame-ancestors`. Camera QR scanning needs HTTPS on any device that is not
localhost.

## D3. TURN relay: not bundled (2026-12-04)

**Spec says:** tpt-cortex acts as a TURN relay when direct P2P fails.

**Chosen:** no TURN server in tpt-cortex. The family mesh is LAN-first, where
host candidates usually connect directly. For peers that cannot connect
directly, run an external TURN server (coturn, BSD-3-Clause, as a separate
program) and pass its credentials in the PWA's ICE configuration.

**Why:** `webrtc-rs`, the only Rust TURN implementation found, pulls in `ring`
and `waitgroup` (Apache-2.0 alone). See `docs/licensing.md`.

## D4. QR code libraries (2026-12-04)

- Generation: `qrcode` (npm, MIT).
- Scanning: `qr-scanner` (npm, MIT). It runs a worker and uses the camera.

## D5. mDNS for LAN discovery (2026-12-04)

`mdns-sd` 0.13 (MIT OR Apache-2.0, MIT clause used). It is pure Rust, with no
`ring` and no OpenSSL. tpt-cortex announces `_tpt-cortex._tcp.local.` and the
PWA reads it through the Hub.

## D6. Peer registration authentication (2026-12-04)

A family key, 32 bytes, held by tpt-cortex (env `TPT_CORTEX_KEY` as 64 hex
characters, or `--key-file`). A peer proves the key with
`token = hex(HMAC-SHA256(key, peer_id || 0x00 || nonce))`, where the nonce is a one-time
challenge from the server (see C2, challenge-response). Comparison is constant-time.
The earlier peer-id-only token is removed.
tpt-cortex refuses to start without a key unless `--insecure-no-auth` is given,
for local development only.

## D7. Policy: permissive licenses outside the spec list (2026-12-04)

**Open item:** `unicode-ident` (in both the core and the cortex stacks) is
`(MIT OR Apache-2.0) AND Unicode-3.0`.

**Recommended and applied:** add `Unicode-3.0` to the allow list in `deny.toml`.
It is a permissive license with no copyleft and no patent clause. It is not one
of the spec's named licenses, so the spec should be amended to match.

## D8. Browser and E2E tooling (2026-12-04)

- PWA: Svelte + TypeScript + Vite, with `vite-plugin-pwa` (MIT) for the service worker.
- Tests: Vitest (MIT) for unit tests. Playwright, for two-peer E2E tests against
  a running tpt-cortex, is Apache-2.0 alone.
  **Recommended:** allow Apache-2.0 for dev-only tooling that is never shipped
  (Playwright, and cargo-deny itself). Shipped dependencies still follow the
  strict list. This needs your confirmation, since the spec says zero Apache-2.0
  inbound dependencies.
- Frames in the browser come from `tpt-family-mesh-wasm`, built with wasm-pack.
- Magic Link compression runs in wasm, through the core `magic_link` codec
  (`flate2` raw deflate, `base64` 0.22). Earlier drafts planned `pako` (MIT). It
  was dropped, so the browser and the core produce identical bytes.
- **Applied:** the recommendation above is in effect, because it was the standing
  instruction to follow recommendations. It is still flagged for your review. The
  Apache-2.0 packages in the npm tree are build-time only (`aria-query`,
  `axobject-query`). A bundle scan found none of them in `dist/`.
- **Owner decision (2026-12-07):** approved. Apache-2.0 and MPL-2.0 are allowed for
  dev-only tooling that is never shipped. This covers Playwright (Apache-2.0),
  `@axe-core/playwright` and `axe-core` (MPL-2.0), build-time `lightningcss`
  (MPL-2.0), and `aria-query` and `axobject-query` (Apache-2.0). The shipped
  dependency rules are unchanged. `spec.txt` carries the amendment, and
  `docs/licensing.md` lists the packages.

## D9. Identity private key in IndexedDB, unencrypted (2026-12-04)

**Scope (corrected 2026-12-07):** this entry covers the identity key only. App data
at rest is plaintext, except vault entries, as recorded in D17. The earlier wording
implied that all family data at rest was encrypted in the vault. That was wrong.

**Question:** should the Noise static private key be encrypted with the vault
passphrase, or stored in the clear?

**Chosen:** stored unencrypted in IndexedDB (`tpt-family-hub`, store `kv`, key
`identity`). The passphrase does not gate the transport.

**Why:** the key authenticates a device to its peers. Encrypting it with a
passphrase would make every app launch ask for the passphrase, which is the
friction this design avoids. Vault entries are encrypted separately (Argon2id plus
XChaCha20-Poly1305, see `spec.txt`). Chat, lists, calendar and album data are not
encrypted at rest (D17). A stolen device profile can impersonate the device on the mesh, which is the same exposure as
any browser-stored credential. Revoking a device means removing its key from
every peer's trust list.

## D10. Family key and peer name in localStorage (2026-12-04)

**Question:** where should the family key the hub needs be stored?

**Chosen:** `localStorage` under `tpt.familyKey` and `tpt.peerId`. It is
convenient, and it lets a reconnect happen without re-entry.

**Risk:** localStorage is readable by any script running on the origin. The CSP
(see `apps/hub/index.html`) and the lack of third-party scripts are what keep it
protected. The family key is also a shared secret. Anyone who has it can register
as any peer id, and the approval gate still stops them from receiving app data
until a person approves. Rotating the key in `TPT_CORTEX_KEY` invalidates old
copies.

## D11. Content Security Policy (2026-12-04)

**Chosen:** a `<meta>` CSP in `apps/hub/index.html`, plus the same policy as a
header in `deploy/Caddyfile.example`. Scripts and workers come from `'self'`,
plus `'wasm-unsafe-eval'` for the wasm module and `blob:` for the QR worker.
`style-src` allows `'unsafe-inline'`, because Svelte injects style attributes.
`frame-ancestors` lives only in the header, because browsers ignore it in a
`<meta>` tag. The E2E test `the app runs under its content security policy`
fails on any violation.

## D12. Browser WebRTC stays in JavaScript (2026-12-07)

**Spec says:** wrap RTCPeerConnection with web-sys inside tpt-family-mesh-wasm.

**Chosen:** `apps/hub/src/lib/peerLink.ts` drives RTCPeerConnection directly. The
wasm module does everything else: framing, scheduling, Noise, vault, Magic Link
codec, presence and blob transfer.

**Why:** web-sys would only move the same browser calls into Rust, with more
glue and no gain in behaviour. The security-relevant parts (handshake,
encryption, the approval gate) are in wasm either way. The wasm crate stays
free of browser networking code.

## D13. Photos are re-encoded before sharing (2026-12-07)

**Chosen:** album imports draw each photo to a canvas and encode JPEG again
(`apps/hub/src/lib/album.ts`). The thumbnail and full-size copies are both
produced this way.

**Why:** this removes EXIF, including GPS location, and applies the orientation
once. Photos are not shared with their original metadata. The cost is a small
quality loss, controlled by the quality setting (0.92 full size).

## D14. Sync wire format on channels (2026-12-07)

- A new link sends, on channel 0, `[0x10, appChannel, 0x01, ...stateVector]`
  for each Yjs document.
- The receiver answers on the app channel with `[0x02, ...diff]`.
- Local edits go out as `[0x02, ...update]` on the app channel, batched per
  channel: lists 50 ms, calendar 500 ms, chat and vault immediately.
- Lists channel tag `0x03` is an ephemeral "who is editing" hint. It is never
  stored in Yjs.
- Album channel tags `0x30` (fetch) and `0x31` (retransmit) are separate from
  the sync tags `0x01` and `0x02`.
- Blob chunks travel on channels 6-15, spread by chunk index.

**Why:** the state vector exchange uses channel 0, as the spec's channel map
requires. The core `SyncMsg` tags are reused, so Rust peers (yrs) and browsers
(Yjs) read the same bytes.

## D15. Vault key and data in the PWA (2026-12-07)

- The vault salt and a check ciphertext live in the vault document, so a wrong
  passphrase is detected without storing the key.
- Each entry is `{title, body}` as JSON, sealed with XChaCha20-Poly1305, and
  stored base64 in Yjs.
- The key is held in memory only and locks after 5 minutes without use.
- Lost passphrase means lost entries. There is no recovery path, and the UI
  says so.

## D16. Review follow-up: open decisions for the owner (2026-12-07)

The security review (`docs/security-review.md`) and the threat model
(`docs/threat-model.md`) raised the points below. This entry records them as open
decisions. It does not settle them. Each needs the owner's choice before 0.2.0.

1. **D9 at-rest scope (S6).** D9 says family data at rest is encrypted in the vault. That
   holds for the vault document (`doc:2`) only. Chat, lists, calendar and album documents
   are plaintext in IndexedDB (`syncDoc.ts`, `store.ts`). Choose one: encrypt those
   documents at rest, or correct D9 and say so in the install guide.
2. **Revocation scope (N4).** Revoking a device acts only on the device where it is
   pressed. Choose one: keep it local, with a runbook (in place), or propagate revocation
   over the mesh, which needs a design for peers that are offline when it is sent.
3. **Hub token (C2).** The registration token is static per peer id and can be replayed.
   Choose whether to change it to challenge-response before 0.2.0. The change alters the
   hub protocol.
4. **Default bind (C1).** `tpt-cortex` binds `0.0.0.0:9911` by default. Choose whether
   the default becomes `127.0.0.1:9911`, which matches D2.
5. **Heartbeat tag (X1).** The PWA uses `0x01` and the core uses `3` on channel 0. Choose
   one value. This changes the wire format.
6. **Vault AAD (V3).** Entries are sealed without associated data. Choose whether to bind
   each entry's id as associated data before the format is frozen.
7. **Advisories (dependency audit).** Choose whether to accept RUSTSEC-2026-0620 (through
   `snow`, not reachable in the wasm build) and RUSTSEC-2026-0215 (through `yrs`,
   unmaintained) until upstream releases fix them.

**Status (2026-12-07):** 1 (S6) is resolved by correcting D9 and recording the plaintext scope in D17. 2 (N4) is accepted as per-device revocation with a runbook (D18). 3 (C2) is done: challenge-response on the hub. 4 (C1) and 5 (X1) are done in earlier work. 6 (V3) is done: entries and the check record are bound to AAD. 7 is split: RUSTSEC-2026-0215 (smallstr) is accepted in D19. RUSTSEC-2026-0620 (snow) is resolved, not accepted: the lock file has snow 0.10.3 and curve25519-dalek 5.1.0, outside the affected 4.0.0 to 4.1.3 range, and `cargo deny` passes with no ignore for it. docs/dependency-audit.md still described snow 0.9.7 and is corrected.

**Passphrase change (item 2, decided 2026-12-07):** `reencrypt_all` now binds each item to its entry id as associated data, matching the vault. Items are passed as `(id, sealed)` pairs, and an item presented under another id is refused. No caller exists in the PWA yet.

## D17. App data at rest in IndexedDB is not encrypted (2026-12-07)

**Found in:** the security review (docs/security-review.md, S6).

**Chosen:** chat, lists, calendar and album metadata are stored as plain Yjs
update bytes in IndexedDB. Only the vault document holds ciphertext, as D15 and
the spec require. The security review found that this is not what D9 said. D9
covers the identity key only, and this entry records the app-data choice.

**Why:** the device is the trust boundary. Anyone with the unlocked browser
profile can already read the app. Encrypting app data at rest would need a
passphrase on every launch, which the family use case rejects. The secrets that
need protecting when a device is lost or seized (vault entries) are sealed
separately. Full-disk encryption is the owner's responsibility for stolen
devices.

**Residual risk:** a stolen, unlocked-profile device exposes family chat, lists,
calendar and album metadata. The threat model lists this under device seizure.

## D18. Revocation is per device (2026-12-07)

Revoking a key removes that device only. A family member who holds the family
key can register a new peer name and ask to join. The approval gate still needs a
person to approve a new key, so the key holder cannot silently receive data. To
cut off a device for good, rotate the family key (docs/backup-and-recovery.md)
and approve the remaining devices again.

**Status (2026-12-07):** accepted for 0.2.0. Runbook:
[docs/backup-and-recovery.md, section 4, Family key rotation](backup-and-recovery.md#4-family-key-rotation).

## D19. Accept the unmaintained smallstr advisory until a yrs migration (2026-12-07)

**Advisory:** RUSTSEC-2026-0215, smallstr 0.3.1, unmaintained. It is pulled in
only by yrs. yrs 0.24, 0.26 and 0.28 still depend on it.

**Chosen:** an explicit ignore in deny.toml with its reason, and a todo.md item
to remove it when yrs drops the dependency. This is not a known vulnerability,
and the crate is never exposed to untrusted input outside yrs' own use.

**Rejected:** a Yjs-layer migration now. It is a larger change than the risk
justifies, and it is not blocking the release decision.

**Also:** RUSTSEC-2026-0620 (curve25519-dalek, via snow) is fixed by moving to
snow 0.10.3. snow 0.10 needs Rust 1.87, so the workspace rust-version is 1.87.
