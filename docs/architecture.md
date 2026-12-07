# Architecture

Status: 2026-12-07 snapshot. The design is in `spec.txt`. Decisions are in
`docs/decisions.md`. This document describes what the code does now. Byte-level
formats are in `docs/protocol.md`. Security properties are in `docs/threat-model.md`.

## Components

| Component | Language | Where | Role |
| --- | --- | --- | --- |
| `tpt-family-mesh-core` | Rust | `crates/tpt-family-mesh-core` | Framing, scheduler, ordering, blob chunking, Yjs sync (yrs), Noise XX, vault crypto, passphrase check, Magic Link codec, heartbeat presence. Pure Rust, no runtime I/O |
| `tpt-family-mesh-wasm` | Rust to wasm | `crates/tpt-family-mesh-wasm` | `wasm-bindgen` wrapper that exposes the core to the PWA |
| `tpt-cortex` | Rust | `crates/tpt-cortex` | Standalone LAN service: WebSocket signaling (`/mesh`), health (`/health`), PWA static files, mDNS announcement. Plain HTTP; TLS comes from a reverse proxy (D2) |
| Hub PWA | Svelte, TypeScript, Vite | `apps/hub` | The user interface, the WebRTC links, Yjs documents, IndexedDB and localStorage storage |
| Reverse proxy | Caddy (external) | `deploy/Caddyfile.example` | HTTPS, security headers, WebSocket proxying to tpt-cortex |
| TURN relay | coturn (external, optional) | not bundled (D3) | Only if a peer cannot connect directly. The PWA does not configure one by default |

The core has no dependency on the network or on storage. The browser supplies both.
`tpt-cortex` does not depend on the core: it relays opaque JSON and never sees
keys, plaintext, or Yjs data.

### Core modules (`crates/tpt-family-mesh-core/src`)

| Module | Purpose |
| --- | --- |
| `lib.rs` | Frame encode and decode, the 16-channel map, `demux` |
| `scheduler.rs` | Weighted deficit round robin: 60/30/10 shares, work-conserving |
| `ordering.rs` | Per-channel sequence numbers. In-order release on ordered channels, immediate release on unordered ones |
| `blob.rs`, `transfer.rs` | Chunking into 24-byte-header chunks, a missing-chunk bitmap, SHA-256 check, retransmit requests, timeouts |
| `sync.rs` | Yjs state vectors and updates (yrs 0.18), the `Batcher` flush windows (50, 500, 0 ms) |
| `presence.rs` | Channel-0 heartbeat tracker, with time passed in by the caller |
| `noise.rs` | `Identity`, `PeerTrust`, Noise XX `Handshake`, transport `Session` |
| `vault.rs` | Argon2id key derivation, XChaCha20-Poly1305 seal and open |
| `passphrase.rs` | Strength heuristic, re-encryption on passphrase change |
| `magic_link.rs` | Magic Link encode and decode, SDP validation, size and decompression limits |

## Data flow: Hub Mode

Hub Mode uses tpt-cortex only to find peers and to relay the WebRTC offer, answer and
ICE candidates. After the data channel opens, traffic does not pass through the server.

```
PWA A                       tpt-cortex                     PWA B
 |  load wasm, identity      |                               |
 |  (IndexedDB 'identity')   |                               |
 |-- ws(s)://host/mesh ----->|                               |
 |<-- challenge {nonce} -------|                               |
 |-- register {id, token} -->|  verify HMAC(key, id||nonce)  |
 |<-- registered {peers} ----|                               |
 |                           |<-- ws, register ------------- |
 |                           |--- peers {A, ...} ----------->|
 |-- signal offer(SDP) ----->|--- signal from A (SDP) ------>|
 |                           |<-- signal answer(SDP) -------- |
 |<-- signal from B (SDP) ---|                               |
 |-- signal ice ... ------->|--- relayed ------------------>|  (trickle ICE, both ways)
 |                                                           |
 |<========= WebRTC data channel "mesh" (DTLS/SCTP) ========>|  direct, LAN host candidates
 |  Noise XX handshake over tag 0x01 messages                |
 |  approval gate (first contact with a key, see below)      |
 |  frames over tag 0x02, Noise-sealed                       |
```

Steps in the PWA (`apps/hub/src/lib`):

1. `mesh.init()` loads the wasm module (`wasm.ts`), reads or creates the device identity
   (`store.ts`, key `identity`), and loads the trusted-key list (key `trusted`).
2. `connectHub(peerId, familyKey)` (`mesh.ts`) stores the peer id and family key in
   localStorage and starts `HubClient` (`hubClient.ts`). `HubClient` opens
   `wss://` or `ws://` to `/mesh` on the same origin.
3. On open, the server sends a one-time `challenge` with a 32-byte nonce. `hubAuth.ts`
   computes `hex(HMAC-SHA256(familyKey, peerId || 0x00 || nonce))` with Web Crypto and sends
   `register`. A captured token is useless on any other connection. On `registered` the PWA knows the online peers.
4. `callHubPeer(peer)` creates an initiator `PeerLink`, creates the offer, and sends it
   as a `signal`. ICE candidates are sent as they are found (`mesh.ts`, `onIceCandidate`).
5. The other side's `onHubSignal` creates a responder `PeerLink`, accepts the offer, and
   returns an answer.
6. When the data channel opens, both sides run the Noise XX handshake (section below).
7. Once a link is `ready`, the PWA sends heartbeats on channel 0 and app frames. The
   Yjs sync code (`syncDoc.ts`) exchanges state vectors and updates. Its behaviour
   between two real devices has not been verified (todo Phase 5, "JS-side Yjs
   integration", and the Phase 10 tests).

Notes:

- The PWA configures no ICE servers. `mesh.ts` never sets `rtcConfig`, and the
  `PeerLink` default is `{}`. So there is no STUN and no TURN. Connections use LAN host
  candidates. Two devices on different networks cannot connect, which matches the
  local-only hosting decision in `todo.md`.
- The server relays `payload` without reading it (`crates/tpt-cortex/src/registry.rs:105-115`).
  The server sets `from` itself.
- The mode setting (`tpt.mode`, `auto`, `hub` or `p2p`, `store.ts`) exists. The automatic
  switching between modes is not complete (todo Phase 3, "Mode switching", is open).

## Data flow: P2P Mode (Magic Link)

P2P Mode uses no server. The two devices exchange the SDP through a link that a
person copies and sends (SMS, a messaging app, or a QR code).

1. Device A: `createInvite()` (`mesh.ts`) creates an initiator link and an offer. It
   waits up to 10 seconds for ICE gathering to finish, so the SDP carries all its
   candidates. It encodes the offer as `<origin>/#join=<payload>` with the wasm function
   `magicLinkEncode` and shows it, as text and as a QR code.
2. Device B: `acceptInvite(text)` decodes the link with `magicLinkDecode`, creates a
   responder link, accepts the offer, waits for gathering, and encodes an answer link.
3. Device A: `completeInvite(text)` decodes the answer and calls `acceptAnswer`.
4. From here the flow is the same as Hub Mode: the data channel opens, Noise runs, and
   the approval gate applies.

The fragment (`#join=...`) is never sent to a server. It remains in the browser
history. See `docs/security-review.md` S3.

## Where WebAssembly is used and where JavaScript is used

| Concern | Runs in | Notes |
| --- | --- | --- |
| Frame encode and decode | wasm | `encodeFrame`, `decodeFrame`, `channelApp`, `maxPayload` |
| Scheduler | wasm | `Scheduler`, used by `peerLink.ts` |
| Blob chunking, reassembly, retransmit | wasm | `BlobSender`, `BlobReceiver`, `encodeRetransmit`, `decodeRetransmit` |
| Heartbeat encode and decode, presence | wasm | `encodeHeartbeat`, `decodeHeartbeat`, `PresenceTracker`. The tag mismatch is in `docs/protocol.md` section 5 |
| Noise XX handshake and transport | wasm | `Identity`, `Trust`, `Handshake`, `Session` |
| Vault key derivation and AEAD | wasm | `vaultNewSalt`, `VaultKey.derive`, `seal`, `open` |
| Passphrase strength | wasm | `checkPassphrase` |
| Magic Link compression and encoding | wasm | `magicLinkEncode`, `magicLinkDecode` (raw deflate and base64url, so the bytes match the Rust side) |
| Hub token (HMAC) | JavaScript, Web Crypto | `hubAuth.ts`. It is not in wasm |
| WebRTC (RTCPeerConnection, data channel) | JavaScript, browser API | `peerLink.ts` |
| Hub WebSocket | JavaScript | `hubClient.ts` |
| Yjs documents (chat, lists, calendar, album, vault) | JavaScript, `yjs` 13.6.33 | `syncDoc.ts`. The native side uses yrs; both produce the same update format |
| Storage | JavaScript, browser API | IndexedDB and localStorage (section below) |
| UI | Svelte | `App.svelte`, `views/*.svelte` |
| QR code generation and scanning | JavaScript | `qrcode` and `qr-scanner`, with a worker |
| Offline shell | JavaScript, service worker | `vite-plugin-pwa` (Workbox) |

Why the split: the security-sensitive code is in Rust, and it is compiled once for
native tests and the wasm build. The browser APIs (WebRTC, storage, UI) have no Rust
equivalent in the wasm crate, so they stay in JavaScript. The one place where
secrets pass from JavaScript into wasm is the passphrase and the private key. Both
are copied in and out, and neither can be wiped on the JavaScript side (see the
security review, V4 and N1).

## The approval gate

The approval gate is the rule that no family data moves until a person has checked
a device's Noise static key. It is implemented in these places:

- `noise.rs:182-199` (`Handshake::finish`): a session is created only if the remote
  static key is in `PeerTrust`.
- `peerLink.ts`, `onHandshakeDone`: if the key is not trusted, the link goes to
  `awaiting-approval`, and nothing is sent on the channel except the handshake. The
  `onApproval` event then asks the UI for a decision.
- `peerLink.ts`, `approve()`: pins the key in the wasm `Trust` object and completes the
  session.
- `mesh.ts`, `approve`, `reject`, `revoke`: store and remove keys in the trust list.
- `App.svelte` (the approval block): shows the full remote key in hex, and a
  `key-changed` warning when the same label was used with another key
  (`logic.ts:26-32`).

States of a link: `connecting` → `handshaking` → (`awaiting-approval` →) `ready`,
or `closed` or `failed`.

What a person has to do: compare the key shown on the new device with the key shown
on the approving device (the new device shows "This device" with the first 16
characters of its key), then press Approve.

Properties and limits:

- A pinned key connects without a prompt on every later contact. That is the design,
  and it is also why revocation matters (below).
- Approval is per key, not per person or per device name.
- Revocation: `mesh.ts`, `revoke(hex)` (line 413) removes the key from the trust list,
  drops live links with that key, and deletes its label. It is reachable from the
  Settings tab, under "Trusted devices" (`views/Settings.svelte:59`). It is **local**:
  it changes only the device where it is pressed. Every other device must revoke the
  key too, or the lost device keeps joining through them. See
  `docs/security-review.md` N4 and `docs/backup-and-recovery.md`.
- The gate protects application data. It does not hide the existence of a device, and
  the hub still sees registered peer ids.

## Storage

All browser storage is for one origin. The family key and the identity key are the
two secrets that matter.

### IndexedDB: database `tpt-family-hub`, version 1, object store `kv`

| Key | Contents | Encrypted? | Why |
| --- | --- | --- | --- |
| `identity` | `{ public, private }`: the device's Noise static keypair | No | D9. The key authenticates the device to peers. Encrypting it with the passphrase would ask for the passphrase at every launch |
| `trusted` | Array of hex public keys the device has approved | No | Not secret. Its integrity is what matters (security review S8) |
| `labelKeys` | Map from a device label to the key last approved under it | No | Used to warn when a label changes key. Reveals the family's device list |
| `doc:1` | Yjs update bytes for chat | **No** | Plaintext family data (S6) |
| `doc:2` | Yjs update bytes for the vault | Yes, the entries are ciphertext. The salt and check value are in the same document | The vault design (spec section 5) |
| `doc:3` | Yjs update bytes for lists | **No** | Plaintext (S6) |
| `doc:4` | Yjs update bytes for calendar | **No** | Plaintext (S6) |
| `doc:5` | Yjs update bytes for album metadata | **No** | Plaintext (S6) |

The `doc:<n>` keys are the channel numbers from `apps/hub/src/lib/channels.ts:42`.
The list above is the set the code writes today, and it is a finding (S6): decision
D9 says family data is encrypted in the vault only, and that is correct only for
`doc:2`.

### localStorage

| Key | Contents | Why |
| --- | --- | --- |
| `tpt.familyKey` | The family key, 64 hex characters, in plaintext | D10. Lets the device reconnect without typing the key again. Protected by the CSP and by the absence of third-party scripts (D11) |
| `tpt.peerId` | The device's name on the hub | Convenience |
| `tpt.mode` | `auto`, `hub` or `p2p` | Convenience |

### Server side

tpt-cortex keeps no data on disk. Its peer registry is in memory and is lost on restart
(`registry.rs`). Its configuration is the command line and the environment (see
`docs/install.md`). Its only secret is the family key, which it reads at startup.

## Ports and addresses

| Address | Served by | Purpose |
| --- | --- | --- |
| `127.0.0.1:9911` (recommended) | tpt-cortex | Plain HTTP and WebSocket. Caddy connects here |
| `0.0.0.0:9911` (the default in code, see security review C1) | tpt-cortex | Same, on every interface. Avoid without a proxy |
| `https://family.lan` (example name) | Caddy | The PWA, `/mesh` and `/health`, over TLS |
| mDNS `_tpt-cortex._tcp.local.` | tpt-cortex | LAN announcement. The PWA does not browse it |

## Implementation status (2026-12-07)

Taken from `todo.md` and the code. Items not listed as done are not verified here.

- Done and tested in the core: framing, scheduler, ordering, blob chunking and
  reassembly, Yjs sync, Noise XX with trust, vault crypto, passphrase check and change,
  Magic Link codec, presence tracker (with the tag mismatch in `docs/protocol.md`).
- Done in the PWA (code present, not all verified on devices): identity, Hub Mode
  connection and signaling, P2P invite and reply links, the approval gate, local Yjs
  persistence (`syncDoc.ts`), vault unlock and auto-lock. Cross-device Yjs sync is
  not verified.
- Present in the PWA but not yet verified: the Settings tab with the trusted-devices
  list and Revoke button, mode switching (`tpt.mode`), QR scanning on a real camera.
- Open: automatic mode switching (todo Phase 3), the service worker install check on
  phones, the three-peer and offline tests, the browser wasm test harness, Argon2
  timing on a phone, and the external crypto review.
