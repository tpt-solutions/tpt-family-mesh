# Publishing plan (recommendation only)

Status: 2026-12-07. **Nothing has been published, tagged, pushed, or released.** This
document is a recommendation for the owner. No publish, tag, or upload command was run, and
none is suggested for an automated run. The owner runs every step below.

## Current state

| Item | Where | State |
| --- | --- | --- |
| `tpt-family-mesh-core` | `crates/tpt-family-mesh-core/Cargo.toml` | `publish = false`. Version comes from the workspace: `0.2.0-dev` |
| `tpt-family-mesh-wasm` | `crates/tpt-family-mesh-wasm/Cargo.toml` | `publish = false`. Path dependency on core has no version |
| `tpt-cortex` | `crates/tpt-cortex/Cargo.toml` | `publish = false`. A server binary, not a library |
| `tpt-family-hub` (PWA) | `apps/hub/package.json` | `"private": true`. Version `0.2.0-dev` |
| Workspace license | root `Cargo.toml` | `MIT OR Apache-2.0`. Crates inherit it |

## Name availability (checked 2026-12-07, read-only)

| Name | Registry | Result |
| --- | --- | --- |
| `tpt-family-mesh-core` | crates.io | 404 (not taken at check time) |
| `tpt-family-mesh-wasm` | crates.io | 404 |
| `tpt-cortex` | crates.io | 404 |
| `tpt-family-mesh` | crates.io | 404 |
| `tpt-family-mesh-wasm` | npm | 404 |
| `tpt-family-hub` | npm | 404 |
| `tpt-family-mesh` | npm | 404 |

A 404 means the name was free when checked. It does not reserve the name. Check again
immediately before publishing. Trademark or brand clearance was not checked.

## Recommendation

**Core to crates.io, wasm to npm, neither yet.**

- `tpt-family-mesh-core` to **crates.io**. Native Rust peers (such as tpt-cortex, or a
  future native client) depend on it through Cargo. It is pure Rust with no runtime
  I/O, so it fits a crate. Its license is `MIT OR Apache-2.0` (workspace), and its
  dependencies are all MIT or MIT-clause dual-licensed (`docs/dependency-audit.md`).
- `tpt-family-mesh-wasm` to **npm**, not crates.io. Its consumers are browser and bundler
  projects, which install a package from npm. wasm-pack builds the npm package from
  the crate, and the crate's `license` field is copied into `package.json`. The crate
  can stay unpublished on crates.io. A crates.io copy would be of little use to anyone.
- `tpt-cortex` is a binary, not a library. Ship it as a release artifact (built per
  platform, with checksums), not on crates.io or npm.
- `apps/hub` is a private application. Ship its build (`apps/hub/dist`) with the
  tpt-cortex release, not as a package.

**Hold both library publishes until the blockers below are cleared.** A crates.io version
can be yanked, but never deleted or reused. npm allows unpublishing only within a short
window after publish, and deprecation after that. Either way, once a 0.2.0 is out, its
code and its claims are public. The crypto code has not had an external review
(todo Phase 11), and the security review lists open findings
(`docs/security-review.md`).

## Blockers before any library publish

1. **External review of the crypto code** (todo Phase 11). Strongly recommended before
   publishing a crate that claims vault encryption. If the owner decides to publish
   without it, the README and crate description must say so.
2. **Version on the path dependency** (`crates/tpt-family-mesh-wasm/Cargo.toml:15`).
   crates.io needs a version on every dependency (`security-review.md`, X2).
3. **cargo-deny passes.** The `bans` failure (wildcard) is the same item as 2. The
   advisories are a separate decision (`docs/dependency-audit.md`): RUSTSEC-2026-0620
   through `snow`, and RUSTSEC-2026-0215 through `yrs`. Record the decision either way.
4. **Protocol decisions settled.** The heartbeat tag mismatch (X1) changes the wire
   format, so it must be fixed before 0.2.0 is frozen. The same goes for any change from
   the review, such as associated data for the vault (V3).
5. **Version set.** Remove `-dev` from the workspace version and choose `0.2.0`, or the
   version the owner wants. The crates.io version cannot be reused after publishing.

## Metadata a crates.io publish needs (owner to add)

Neither core nor wasm has these yet. Add them in `Cargo.toml`. The values are the
owner's decisions.

- `repository` and `homepage`: the public repository URL, which does not exist yet in
  the tree.
- `readme`: a crate-level README, or a path to one.
- `keywords` and `categories`: optional, but helpful for search.
- `documentation`: optional.
- `description`: present for both crates.

### License files inside each crate

`LICENSE-MIT` and `LICENSE-APACHE` sit at the repository root. `cargo package` includes
only files inside the crate directory. Without copies, the published package has the
license expression but not the license texts. Copy both files into each published crate
directory before packaging. This is the owner's action, and it is not done here.

### npm package (wasm)

The package produced by `wasm-pack` takes its name and license from `Cargo.toml`.
Check the generated `pkg/package.json` for:

- `name`: `tpt-family-mesh-wasm`, or a scope the owner controls (scopes were not checked).
- `license`: `MIT OR Apache-2.0`.
- `repository`, `description`, and `files`, so the LICENSE files ship in the package.

## Steps the owner would run

Each step is the owner's. None is run by this review.

1. Resolve blockers 1 to 5 above, and record the decisions in `docs/decisions.md`.
2. Add the crates.io metadata and copy the license files into each crate directory.
3. Check the names again on crates.io and npm.
4. Dry-run the packaging, which does not publish:
   - `cargo package -p tpt-family-mesh-core --list` to see the file list.
   - `cargo publish -p tpt-family-mesh-core --dry-run` to check the upload without sending it.
5. Build the wasm package, and check its metadata:
   - `wasm-pack build crates/tpt-family-mesh-wasm --target web --release`
   - `npm pack --dry-run` inside the generated package folder, to see the file list.
6. Log in to crates.io with the owner's account and token (`cargo login`). Publish the
   core crate (`cargo publish -p tpt-family-mesh-core`). That step is irreversible
   apart from yanking.
7. Log in to npm with the owner's account, and publish the wasm package with `npm publish`
   (for a scoped name, `--access public`). That step is also not reversible in practice.
8. Create the git tag `v0.2.0` after the publishes succeed, and attach release artifacts
   (tpt-cortex binaries per platform, the PWA build, checksums). Finish the release notes
   from `docs/release-notes-0.2.0.md`, removing the draft marker.

## Things this plan does not cover

- The PWA's hosting. It is served by tpt-cortex on the owner's network, and nothing is
  hosted on the internet (`todo.md`, "Hosting: local only").
- Signing of release binaries and PWA assets. The design does not sign them. Consider it
  before 1.0.
- Trademark checks for "TPT" and the product name.
