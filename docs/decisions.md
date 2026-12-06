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
`token = hex(HMAC-SHA256(key, peer_id))`. Comparison is constant-time.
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

## D9. Identity private key in IndexedDB, unencrypted (2026-12-04)

**Question:** should the Noise static private key be encrypted with the vault
passphrase, or stored in the clear?

**Chosen:** stored unencrypted in IndexedDB (`tpt-family-hub`, store `kv`, key
`identity`). The passphrase does not gate the transport.

**Why:** the key authenticates a device to its peers. Encrypting it with a
passphrase would make every app launch ask for the passphrase, which is the
friction this design avoids. Family data at rest is encrypted separately, in the
vault (Argon2id plus XChaCha20-Poly1305, see `spec.txt`). A stolen device
profile can impersonate the device on the mesh, which is the same exposure as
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
