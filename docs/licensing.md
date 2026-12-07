# Licensing policy and dependency audit

Outbound license: `MIT OR Apache-2.0` (see `LICENSE-MIT` and `LICENSE-APACHE`).
SPDX identifier for source files: `MIT OR Apache-2.0`.

## Inbound dependency policy

| Category | Rule |
| --- | --- |
| Allowed | MIT, BSD-3-Clause, Zlib, ISC, Unlicense |
| Dual-licensed (`X OR Apache-2.0`, `MIT OR Apache-2.0`) | Allowed only when the MIT clause is the one used. Each needs a reviewed entry in `deny.toml` `[licenses.exceptions]` |
| Denied | Apache-2.0 alone, GPL-3.0, AGPL-3.0, MPL-2.0, anything not listed above (shipped code only; see the dev-only exemption below) |

Cargo cannot select a license clause for a dependency. The MIT choice for dual
crates is therefore a review obligation, recorded in the exceptions list, and
not something the build enforces.

Run `cargo deny check licenses` before merging. CI runs it (see Phase 1).

## Audit: planned crates (cargo metadata, resolved 2026-12-04)

| Crate | Version | License field | Notes |
| --- | --- | --- | --- |
| snow | 0.9.7 | Apache-2.0 OR MIT | Use MIT clause. With `default-features = false` the graph contains no `ring` |
| argon2 | 0.5.3 | MIT OR Apache-2.0 | Use MIT clause |
| chacha20poly1305 | 0.10.1 | Apache-2.0 OR MIT | Use MIT clause |
| serde | 1.0.229 | MIT OR Apache-2.0 | Use MIT clause |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | Use MIT clause |
| postcard | 1.2.0 | MIT OR Apache-2.0 | Use MIT clause |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | Use MIT clause |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | Use MIT clause |
| yrs | 0.18.8 | MIT | Single license |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | Use MIT clause (fallback for Rust-side compression) |
| webrtc (webrtc-rs) | 0.9.0 | MIT OR Apache-2.0 | Native only (tpt-cortex). Pulls in ring and waitgroup, see below |

## Findings

1. **Wasm / core crypto set is clean.** A graph of snow, argon2, chacha20poly1305,
   postcard, serde, serde_json and flate2 contains no `ring`, no Apache-only
   crate, and no GPL/AGPL/MPL crate. All entries are MIT, or MIT OR Apache-2.0
   (MIT clause used).
2. **`webrtc` 0.9.0 is a policy problem.** It brings in:
   - `ring` 0.17.14, licensed `Apache-2.0 AND ISC`. This violates the no-ring decision.
   - `waitgroup` 0.1.2, licensed `Apache-2.0` alone. This is denied outright.
   - `ring` 0.16.20 (no license field), used by `rcgen` and `webrtc-dtls`.
   This is the reason `webrtc-rs` must stay out of `tpt-family-mesh-wasm`, and
   it must also be reviewed before it is used in tpt-cortex. Decide before
   Phase 3 whether tpt-cortex needs `webrtc-rs` at all, or whether it should
   relay signaling only.
3. **`ring` is not in the wasm graph** when `snow` is built with
   `default-features = false`, and the wasm crate does not depend on `webrtc`.

## Open items

- Confirm the copyright holder name (currently "TPT Solutions" in `LICENSE-MIT`).
- Decide the TURN relay implementation for tpt-cortex (webrtc-rs contains a
  TURN server, but it brings in the denied crates above).
- Decide the QR code library (JS or Rust) and the mDNS crate, then audit both.

## Added with the core crypto and blob modules (2026-12-04)

| Crate | Version | License field | Used for |
| --- | --- | --- | --- |
| argon2 | 0.5.3 | MIT OR Apache-2.0 | Argon2id vault key derivation (MIT clause) |
| chacha20poly1305 | 0.10.1 | Apache-2.0 OR MIT | XChaCha20-Poly1305 (MIT clause) |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | Blob hash verification (MIT clause) |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | Zeroing the vault key on drop (MIT clause) |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | Salts and nonces (MIT clause) |

Transitive entries that need a policy decision (not resolved here):

- `unicode-ident` 1.0.27: `(MIT OR Apache-2.0) AND Unicode-3.0`. The `Unicode-3.0`
  license is permissive but is not on the spec's allow list. It comes in through
  the proc-macro chain (build time only). Decide whether to add `Unicode-3.0`
  to the allow list in `deny.toml` and to the spec.
- `wasi` 0.11.1: `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`. Selecting
  the MIT option satisfies the policy. It is build-time only.

## snow feature selection (verified 2026-12-04)

`snow` is built with `default-features = false, features = ["default-resolver"]`.
`default-resolver` selects the pure-Rust RustCrypto primitives. Without a resolver
feature, `snow`'s `Builder` does not compile. The `ring-resolver` feature is not
enabled. `cargo tree -p tpt-family-mesh-core -i ring` reports no match.
Licenses of the core dependency closure (55 crates) were checked: all are MIT,
BSD-3-Clause, ISC, Zlib, Unlicense, or dual MIT OR Apache-2.0 (MIT clause used),
except `unicode-ident` (`Unicode-3.0`), which is an open policy question above.

## yrs and the sync module (verified 2026-12-04)

`yrs` 0.18.8 is MIT. The core dependency closure is now 73 crates, and `ring` is
absent. Entries with a compound license (for example `Unlicense OR MIT`,
`MIT OR Apache-2.0 OR LGPL-2.1-or-later`, `Apache-2.0 WITH LLVM-exception OR
Apache-2.0 OR MIT`, `MIT OR Apache-2.0 OR BSD-1-Clause`) have an MIT option, which
is the one selected. `unicode-ident` (`Unicode-3.0`) is still the open question.

## Third batch (flate2, base64, transfer and passphrase modules)

`base64` 0.22.1 and `flate2` 1.1.11 are MIT OR Apache-2.0 (MIT clause used). `miniz_oxide`
(via flate2) is MIT OR Zlib OR Apache-2.0 (MIT clause used). `ring` remains absent.

## Dev-only exemption (owner-approved 2026-12-07)

Apache-2.0 and MPL-2.0 are allowed for dev-only tooling that is never shipped
(decision D8, amendment in spec.txt). Packages covered, as checked in
`apps/hub/node_modules`:

| Package | Version | License | Use |
|---|---|---|---|
| @playwright/test | 1.65.2 | Apache-2.0 | E2E tests |
| @axe-core/playwright | 4.14.1 | MPL-2.0 | Accessibility audit in E2E |
| axe-core | 4.14.1 | MPL-2.0 | Pulled in by the axe plugin |
| lightningcss | 1.33.0 | MPL-2.0 | Build-time CSS tooling (Vite) |
| aria-query | 5.3.1 | Apache-2.0 | Build-time tooling, transitive (not shipped) |
| axobject-query | 4.1.0 | Apache-2.0 | Build-time tooling, transitive (not shipped) |

Shipped dependencies (the PWA bundle, the wasm and the cortex binary) still follow
the strict list above. `zxcvbn` (MIT, shipped, passphrase strength) is on that list.
