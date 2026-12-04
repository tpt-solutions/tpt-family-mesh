# tpt-family-mesh

A peer-to-peer mesh for family apps (chat, lists, calendar, album, vault),
multiplexed over a single WebRTC data channel. Design: [spec.txt](spec.txt).
Progress: [todo.md](todo.md).

## Status

Early development (0.2.0-dev). Implemented so far:

- `tpt-family-mesh-core`: frame encoding/decoding, the 16-channel map, and the
  demultiplexer. Pure Rust, no runtime dependencies.
- `tpt-family-mesh-wasm`: wasm-bindgen wrapper over the core.

Not yet implemented: scheduler, transport, signaling, crypto, the PWA, and
tpt-cortex. See `todo.md`.

## Layout

```
crates/tpt-family-mesh-core   framing, channel map, demux (native + wasm)
crates/tpt-family-mesh-wasm   wasm-bindgen API for the PWA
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
