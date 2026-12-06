# tpt-family-mesh

A peer-to-peer mesh for family apps (chat, lists, calendar, album, vault),
multiplexed over a single WebRTC data channel. Design: [spec.txt](spec.txt).
Progress: [todo.md](todo.md).

## Status

Early development (0.2.0-dev, not released). Code exists for the core, the wasm
wrapper, the tpt-cortex signaling server, and the Hub PWA. Several parts are not yet
verified on real devices, and some security items are open. See `todo.md` for progress
and `CHANGELOG.md` for known issues.

- Setup for the family and the server: [docs/install.md](docs/install.md)
- Architecture and wire formats: [docs/architecture.md](docs/architecture.md),
  [docs/protocol.md](docs/protocol.md)
- Security: [docs/threat-model.md](docs/threat-model.md),
  [docs/security-review.md](docs/security-review.md),
  [docs/dependency-audit.md](docs/dependency-audit.md)
- Backup and recovery: [docs/backup-and-recovery.md](docs/backup-and-recovery.md)

## Layout

```
crates/tpt-family-mesh-core   framing, scheduler, sync, Noise, vault, Magic Link (native + wasm)
crates/tpt-family-mesh-wasm   wasm-bindgen API for the PWA
crates/tpt-cortex             signaling server and PWA static files (plain HTTP, behind a proxy)
apps/hub                      Hub PWA (Svelte, TypeScript, Vite)
deploy/Caddyfile.example      HTTPS reverse proxy example
docs/licensing.md             license policy and dependency audit
deny.toml                     cargo-deny license policy
```

## Build and test

Requires Rust stable with the `wasm32-unknown-unknown` target.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p tpt-family-mesh-wasm --target wasm32-unknown-unknown
cargo deny check licenses      # needs cargo-deny installed
```

## License

Outbound: dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE).

Inbound dependencies: only MIT, BSD-3-Clause, Zlib, ISC and Unlicense, plus
dual-licensed (`MIT OR Apache-2.0`) crates where the MIT clause is used. Apache-2.0-only,
GPL, AGPL and MPL crates are not allowed. The full policy and audit are in
[docs/licensing.md](docs/licensing.md).
