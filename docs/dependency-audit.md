# Dependency audit

Run date: 2026-12-07. Read-only. No lockfile, `node_modules`, or project file was
changed. `npm audit fix` was not run. The tools were already installed:
cargo-deny 0.20.2 and cargo-audit 0.22.2 (`cargo-audit-audit`). Advisory data was
fetched from the RustSec and GitHub advisory databases on the day of the run, so the
results will change as new advisories are published.

## Commands run

| Where | Command | Exit | Result |
| --- | --- | --- | --- |
| workspace root | `cargo deny check` | 3 | advisories FAILED, bans FAILED, licenses ok, sources ok |
| workspace root | `cargo audit` | 1 | 1 vulnerability, 1 allowed warning (unmaintained) |
| workspace root | `cargo metadata --locked` | 0 | 168 packages resolved |
| workspace root | `cargo tree --locked -i ring` / `openssl` / `openssl-sys` / `aws-lc-sys` / `aws-lc-rs` | no match | none of these is in the resolved graph |
| `apps/hub` | `npm audit --omit=dev` | 0 | found 0 vulnerabilities |
| `apps/hub` | `npm audit` | 1 | 4 moderate, all in dev tooling |
| `apps/hub` | `npm ls --all --omit=dev --parseable`, `npm ls --all --parseable` | 0 | 4 production paths, 417 paths in total |

The npm license table came from a read-only Node script that reads `package.json`
from each installed package directory. Nothing was installed or changed.

## Rust: cargo-deny

`cargo deny check` (config `deny.toml`) returned the following.

**Errors (2 blocking categories):**

1. `error[vulnerability]` RUSTSEC-2026-0620, `curve25519-dalek` 4.1.3. Path:
   `curve25519-dalek` 4.1.3 → `snow` 0.9.7 → `tpt-family-mesh-core` → `tpt-family-mesh-wasm`. (Resolved: the lock now has snow 0.10.3 and curve25519-dalek 5.1.0.)
   Shipped code: yes (core and wasm). Details and applicability are below.
2. `error[unmaintained]` RUSTSEC-2026-0215, `smallstr` 0.3.1. Path:
   `smallstr` → `yrs` 0.18.8 → `tpt-family-mesh-core` → `tpt-family-mesh-wasm`.
   Shipped code: yes (core and wasm).
3. `error[wildcard]` in `crates/tpt-family-mesh-wasm/Cargo.toml:15`. The path
   dependency `tpt-family-mesh-core = { path = "../tpt-family-mesh-core" }` has no
   version. This is a project configuration problem, not an advisory. It is the
   reason the `bans` check fails. It also blocks any crates.io publish (see
   `docs/publishing-plan.md`). Fix: add `version = "0.2.0-dev"` to that line. This
   file is not in this agent's ownership, so it is recorded here and not changed.

**Warnings (no effect on the result):**

- `warning[duplicate]` for 8 crates with more than one version in the graph:
  `getrandom` (0.2.17, 0.3.4, 0.4.3), `r-efi` (5.3.0, 6.0.0), `rand_core` (0.6.4,
  0.9.5), `socket2` (0.5.10, 0.6.5), `syn` (2.0.119, 3.0.10), `thiserror` (1.0.69,
  2.0.21), `thiserror-impl` (1.0.69, 2.0.21), `windows-sys` (0.52.0, 0.59.0, 0.61.2).
  These come from different parts of the tree. None is a security issue, and
  `multiple-versions` is set to `warn` in `deny.toml`.
- `warning[license-not-encountered]`: `ISC` is in the allow list but no crate in the
  graph uses it. Harmless. It is a sign that the earlier planned `ring` path is gone.

`licenses ok` and `sources ok` both passed.

## Rust: cargo-audit

`cargo audit` scanned `Cargo.lock` (152 crate dependencies) against 1617 advisories.

| ID | Crate | Kind | Shipped? | Applies to shipped code? |
| --- | --- | --- | --- | --- |
| RUSTSEC-2026-0620 | RESOLVED (2026-12-07): `curve25519-dalek` now 5.1.0 via `snow` 0.10.3 (was 4.1.3 via `snow` 0.9.7) | vulnerability: wrong results from the AVX-512 scalar-multiplication backend | core and wasm | Not on the default builds. See the analysis below |
| RUSTSEC-2026-0215 | `smallstr` 0.3.1 (via `yrs` 0.18.8) | unmaintained (allowed warning) | core and wasm | No known vulnerability. The crate will receive no fixes |

The advisory output does not give a CVSS score for either one. Severity below is
judged from the advisory text.

### RUSTSEC-2026-0620 analysis

- The advisory affects `curve25519-dalek` 4.0.0 to 4.1.3 only on specific build
  settings: a nightly toolchain with the unstable AVX-512 backend, or a stable build
  with `--cfg curve25519_dalek_backend="avx512"`, or `target-feature` flags for
  `avx512ifma` and `avx512vl` (or `target-cpu=native` on an AVX-512 CPU). The
  advisory table lists the exact conditions for each version range.
- The wasm artifact is built for `wasm32-unknown-unknown`, which has no AVX-512
  target features. The advisory's own text says the other backends (serial, fiat,
  AVX2 simd) are unaffected. The wasm build is therefore not affected.
- `tpt-cortex` does not depend on `snow` or `curve25519-dalek` (checked: the
  normal-dependency closure of `tpt-cortex` contains no `curve25519-dalek`).
- The advisory describes incorrect results for scalar multiplication on Edwards and
  Ristretto points, and for Ed25519. Snow uses the X25519 (Montgomery) function for
  the Noise handshake, and this project uses no Ed25519 or Ristretto code. The
  advisory also says `x25519-dalek`'s x-only multiplication is unaffected. Snow's
  code path was not traced line by line.
- Conclusion: not reachable in the shipped wasm build, and not in the native server.
  The core crate would be affected only by a native build for an AVX-512 target with
  the flags above. That is not a distributed artifact.
- Fix: upgrade `snow` to a release that uses `curve25519-dalek` 5.1 or later. The
  advisory suggests `cargo update -p curve25519-dalek`. That will not work while
  `snow` 0.9.7 pins the 4.x series. Not attempted here, because it changes the lock.
  Track `snow` releases. Record the acceptance in this file when the owner decides
  whether to accept the advisory until then.

### RUSTSEC-2026-0215 analysis

- `smallstr` is an unmaintained small-string helper used inside `yrs` (the Yjs
  port). No vulnerability is listed. The risk is that bugs found later in `smallstr`
  will not be fixed upstream.
- The advisory says "No safe upgrade is available". The fix has to come from `yrs`.
- Fix: track `yrs` releases. Re-run `cargo audit` before each release.

### Other Rust notes

- The Rust graph contains no `ring`, `openssl`, `openssl-sys`, `aws-lc-sys`,
  `aws-lc-rs`, `waitgroup`, or `webrtc` crate. `Cargo.lock` has 168 `name =` entries
  and none of these names.
- `tpt-cortex`'s normal dependency closure has 80 crates. The wasm crate's normal
  closure has 65 crates. Dev-only crates such as `wasm-bindgen-test` are not in either.

## Rust: license check

cargo-deny's `licenses` check passed against the allow list in `deny.toml`
(`MIT`, `BSD-3-Clause`, `Zlib`, `ISC`, `Unlicense`, `Unicode-3.0`). The
`cargo metadata` license fields for the 168 packages:

| License expression | Packages |
| --- | --- |
| `MIT OR Apache-2.0` | 102 |
| `Apache-2.0 OR MIT` | 15 |
| `MIT/Apache-2.0` | 2 |
| `Apache-2.0/MIT` | 2 |
| `MIT` | 27 |
| `Unlicense OR MIT` and `Unlicense/MIT` | 5 |
| `BSD-3-Clause` | 2 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 3 (`wasi`, `wasip2`, `wit-bindgen`) |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 2 |
| `0BSD OR MIT OR Apache-2.0` | 1 (`adler2`) |
| `MIT OR Apache-2.0 OR BSD-1-Clause` | 1 |
| `MIT OR BSD-3-Clause` | 1 |
| `MIT OR Zlib OR Apache-2.0` | 1 (`miniz_oxide`) |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 (`unicode-ident`) |
| `Zlib` | 1 |

Required checks:

- **No ring, openssl, or aws-lc.** Confirmed: none is in `Cargo.lock`, and none is
  in the resolved graph (`cargo tree -i` finds no match for any of them).
- **No Apache-2.0-only shipped dependency.** Confirmed: no package has the license
  `Apache-2.0` alone. Every Apache-2.0 entry is an `OR` with MIT, or `WITH
  LLVM-exception OR Apache-2.0 OR MIT`.
- **Dual licenses resolved to MIT.** Every `X OR Apache-2.0` expression above (132
  packages in total) is accepted because its MIT option is in the allow list.
  cargo-deny records only that the expression is satisfied, not which clause was
  used. The project policy in `docs/licensing.md` says the MIT clause is used. That is
  the outcome of the allow list, not a separate record. The `docs/licensing.md` plan
  to list each dual crate under `[licenses.exceptions]` is not needed. `deny.toml`
  does not need it, because an `OR` expression with an allowed option passes.
- **Unicode-3.0** (`unicode-ident`) is accepted by `deny.toml`, as decision D7 records.
  The allow-list entry is the only change needed for that crate.

## npm: production dependencies

`npm ls --omit=dev` lists the following shipped packages. All are MIT:

| Package | Version | License |
| --- | --- | --- |
| `yjs` | 13.6.33 | MIT |
| `lib0` | 0.2.120 | MIT |
| `isomorphic.js` | 0.2.5 | MIT |

Packages in `devDependencies` are not production dependencies, but Vite bundles
the ones the PWA imports into `dist/`. These are all MIT: `qrcode` 1.5.4, `qr-scanner`
1.4.2, `svelte` 5.60.1, and the Workbox runtime pulled in by `vite-plugin-pwa`.

## npm: production audit

`npm audit --omit=dev` reports 0 vulnerabilities.

## npm: full audit (dev tooling)

`npm audit` reports 4 moderate vulnerabilities, all in one chain:

| Package | Advisory | Summary |
| --- | --- | --- |
| `glob` (<= 14.0.5) | GHSA-3g3m-2fjr-6pw4 | AbortSignal cancellation bypass allows post-timeout filesystem traversal |
| `glob` | GHSA-c6wh-w8c3-cv3g | An absolute `ignore` pattern is bypassed when the `root` or `cwd` path contains braces |
| `minimatch` (7.0.0 to 11.0.7) | GHSA-g3hv-75wg-m249 | Potential denial of service through `globparts` amplification |
| `minimatch` | GHSA-c859-jr93-m5j4 | `minimatch.escape()` output matches more or less than the literal input |

Chain: `minimatch` and `glob` → `workbox-build` 7.4.1 → `vite-plugin-pwa` 2.0.0.

Applicability: `workbox-build` runs during `vite build` to generate the service
worker. It is build-time only and is not in `dist/`. The glob patterns are fixed in
`vite.config.ts`, so the path-traversal and bypass cases do not arise from untrusted
input. Still, the chain runs on the build machine, so the result is a development
risk, not a runtime one.

npm suggests `npm audit fix --force`. That command installs `vite-plugin-pwa@1.1.0`,
which is a downgrade and a breaking change. Do not run it. The clean fix is a
`vite-plugin-pwa` release whose `workbox-build` depends on a fixed `glob` and
`minimatch`. Re-check when one is published.

A string search of `apps/hub/dist` for `aria-query`, `axobject-query`,
`lightningcss`, and `playwright` found nothing. This supports the claim in D8 that
the Apache-2.0 build tools are not bundled. It is a search, not a proof of absence.

## npm: Apache-2.0 and MPL-2.0 packages

Thirteen Apache-2.0 packages and two MPL-2.0 packages are in the full tree. None is
in the production tree. All are build-time or test-time only.

| Package | Version | License | Use | Build-time only? |
| --- | --- | --- | --- | --- |
| `@playwright/test` | 1.65.2 | Apache-2.0 | E2E tests | Yes (test only) |
| `playwright` | 1.65.2 | Apache-2.0 | E2E tests | Yes (test only) |
| `playwright-core` | 1.65.2 | Apache-2.0 | E2E tests | Yes (test only) |
| `expect-type` | 1.4.0 | Apache-2.0 | Vitest type tests | Yes (test only) |
| `typescript` | 6.0.3 | Apache-2.0 | Type checking (`svelte-check`) | Yes (compile time; output is JavaScript) |
| `aria-query` | 5.3.1 | Apache-2.0 | Svelte compiler accessibility checks | Yes |
| `axobject-query` | 4.1.0 | Apache-2.0 | Svelte compiler accessibility checks | Yes |
| `baseline-browser-mapping` | 2.11.42 | Apache-2.0 | Browser target data for the build | Yes |
| `detect-libc` | 2.1.2 | Apache-2.0 | Native binary selection for build tools | Yes |
| `ejs` | 3.1.10 | Apache-2.0 | Template engine used by build tooling | Yes |
| `jake` | 10.9.4 | Apache-2.0 | Build tool dependency | Yes |
| `filelist` | 1.0.6 | Apache-2.0 | Build tool dependency (used by `jake`) | Yes |
| `@trickfilm400/rollup-plugin-off-main-thread` | 3.0.0-pre1 | Apache-2.0 | Rollup plugin in the build chain | Yes |
| `lightningcss` | 1.33.0 | MPL-2.0 | CSS transform in the Vite build | Yes |
| `lightningcss-win32-x64-msvc` | 1.33.0 | MPL-2.0 | Windows binary for `lightningcss` | Yes |

The `ejs`, `jake`, `filelist` and the rollup plugin were not traced to their exact
parent package. They are dev-only in the lock. The build-time claim holds for every
row because none is in the production tree.

Policy questions for the owner (npm is not covered by `deny.toml`):

- The `licensing.md` policy denies MPL-2.0 for inbound dependencies. D8 approved
  Apache-2.0 for dev-only tooling only. It did not mention MPL-2.0. `lightningcss`
  is MPL-2.0 and dev-only. Decide whether it is allowed, and record the decision in
  `docs/decisions.md`.
- Other non-MIT licenses in the dev tree, outside the Rust policy: `BlueOak-1.0.0`
  (`glob`, `minimatch`, `lru-cache`, `path-scurry`, `jackspeak`, `minipass`,
  `graceful-fs`, `package-json-from-dist`, `@isaacs/cliui`), `CC-BY-4.0`
  (`caniuse-lite`, data only), and `(MIT OR CC0-1.0)` (`type-fest`). All dev-only.

## Full npm license list

The full per-package list (417 rows: name, version, license, `prod` or `dev-only`)
was produced at review time and is not stored in the repository. Re-create it with
the read-only commands above if needed.

## Items for the owner

1. Fix the wasm path dependency version (`crates/tpt-family-mesh-wasm/Cargo.toml:15`).
   This clears the `bans` failure and is needed for publishing.
2. RUSTSEC-2026-0620 is resolved by the snow 0.10.3 bump (decided 2026-12-07; see docs/decisions.md D16). The text below records the earlier analysis. Previously: decide whether to accept it until `snow` releases a fix, and record
   the decision in `docs/decisions.md`. The analysis above says it is not reachable in
   the shipped wasm build.
3. Track `yrs` for RUSTSEC-2026-0215. No action is possible now.
4. Do not run `npm audit fix --force`. Re-check the `vite-plugin-pwa` chain when a new
   release is out.
5. Decide the MPL-2.0 question for `lightningcss` and the non-MIT npm dev licenses.
6. Re-run `cargo deny check` and `cargo audit` before each release. The advisory
   database changes daily.
