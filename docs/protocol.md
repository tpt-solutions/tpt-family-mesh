# Protocol reference

Status: 2026-12-07 snapshot. Every number below was checked against the source file
named next to it. Where the PWA and the Rust core disagree, the disagreement is
stated, not resolved. The wire format is not yet frozen, so re-check these numbers
before a release.

Conventions: all multi-byte integers are big-endian unless stated. "KiB" is 1024
bytes. The spec writes "60KB"; the code uses 60 x 1024 = 61,440 bytes, and this
document uses the code's value.

## 1. Mesh frame

One frame is one WebRTC data-channel message, before Noise encryption (section 4).

```
+-----------+----------------+-------------------+-----------------------+
| channel_id| sequence       | payload_length    | payload               |
| u8        | u32 BE         | u16 BE            | payload_length bytes  |
+-----------+----------------+-------------------+-----------------------+
   1 byte      4 bytes          2 bytes
```

| Item | Value | Source |
| --- | --- | --- |
| Header length | 7 bytes (`HEADER_LEN`) | `crates/tpt-family-mesh-core/src/lib.rs:32` |
| Max payload | 61,440 bytes (60 KiB), `MAX_PAYLOAD` | `lib.rs:36` |
| Channel ids | 0 to 15 (`CHANNEL_COUNT` = 16) | `lib.rs:39` |
| `sequence` | Per channel, starts at 0 and increments on each send | `apps/hub/src/lib/peerLink.ts` (`seq` array, `send`) and `crates/tpt-family-mesh-core/src/ordering.rs:30` |
| Length check | Encode rejects payloads above 60 KiB. Decode rejects a declared length above 60 KiB, a short body, or trailing bytes | `lib.rs:222-268` |
| Routing | Uses the header only. The payload is never parsed by the demultiplexer | `lib.rs:277-282` |

The `payload_length` field is a u16, so the 60 KiB limit is a stricter bound than the
field width allows. This is intentional (todo: "fixes the 64KB vs u16 mismatch").

## 2. Channel map

`CHANNELS` in `lib.rs:66-179` declares each channel's app, priority, and delivery
mode. The PWA's `apps/hub/src/lib/channels.ts:5-12` uses the same ids.

| Id | App | Priority | Reliable | Ordered | Use |
| --- | --- | --- | --- | --- | --- |
| 0 | system | Critical | no | no | Heartbeats and presence; Yjs state-vector requests (section 5) |
| 1 | tpt-chat | High | yes | yes | Chat (Yjs document) |
| 2 | tpt-vault | High | yes | yes | Vault (Yjs document, ciphertext only) |
| 3 | tpt-lists | Medium | yes | yes | Lists (Yjs document) and ephemeral "who is editing" hint (tag 0x03) |
| 4 | tpt-calendar | Medium | yes | yes | Calendar (Yjs document) |
| 5 | tpt-album-meta | Low | yes | yes | Album metadata, and the album control messages (section 6) |
| 6 to 15 | tpt-album-blob | Low | no | no | Blob chunks (section 6) |

Two notes:

- The `reliable` and `ordered` columns are the mesh-level labels in `lib.rs`. The
  WebRTC data channel the PWA opens is `ordered: true` and uses SCTP's default
  reliability (`peerLink.ts:77`). Channels 0 and 6 to 15 therefore run over a reliable,
  ordered transport. Unreliable delivery is not implemented at the transport layer.
  Head-of-line blocking can still happen for blob chunks behind a stalled reliable
  message. The fairness of the scheduler (section 3) limits the damage.
- Channel 0 is declared unreliable, but the comment at `lib.rs:63-65` says state-vector
  messages on it are sent reliably, "per message". The PWA sends everything through
  the same data channel, so this is a label, not a guarantee.

## 3. Scheduler

`crates/tpt-family-mesh-core/src/scheduler.rs:18-28`: deficit round robin with a
quantum of 64 bytes per unit of weight.

| Channels | Weight each | Share |
| --- | --- | --- |
| 0, 1, 2 | 660 | 60% (1980 of 3300) |
| 3, 4 | 495 | 30% (990 of 3300) |
| 5 to 15 | 30 | 10% (330 of 3300) |

The spec says blob channels may burst to 100% when others are idle. The scheduler is
work-conserving (`scheduler.rs:1-8`, and "an idle channel does not bank credit" at
`scheduler.rs:60`). The test `album_bursts_to_full_link_when_others_idle` (`scheduler.rs:177`)
checks it.

The PWA's `peerLink.ts` pumps frames from a `Scheduler` into the data channel while
`bufferedAmount` is below 1 MiB (1,048,576 bytes), and resumes below 256 KiB. The
queue for one link is capped at 8 MiB (8,388,608 bytes). Both numbers are in
`peerLink.ts` near its header comment.

## 4. Noise envelope on the `mesh` data channel

The PWA opens one data channel labelled `mesh` (`MESH_CHANNEL_LABEL`, `peerLink.ts:19`).
Each data-channel message is:

```
+-----+---------------------------------------------+
| tag | body                                        |
| u8  |                                             |
+-----+---------------------------------------------+
```

| Tag | Name | Body |
| --- | --- | --- |
| `0x01` | handshake | One Noise XX handshake message. Handshake messages carry no payload |
| `0x02` | transport | One Noise transport message: `seal(frame)` where `frame` is a complete mesh frame (section 1) |

Any other tag is an error and fails the link (`peerLink.ts`, `onData`, "unknown envelope tag").

Handshake (`crates/tpt-family-mesh-core/src/noise.rs`):

- Pattern: `Noise_XX_25519_ChaChaPoly_BLAKE2s` (`noise.rs:11`). Crypto backend: snow 0.9.7 with
  `default-resolver` (pure Rust, no `ring`).
- Three messages. The initiator (the side that created the data channel) sends
  message 1 and message 3. The responder sends message 2 (`noise.rs:140-169`). The
  PWA sends the first message when the channel opens (`peerLink.ts`, `beginHandshake`).
- Maximum handshake message size: 65,535 bytes (`noise.rs:13`).
- After message 3, the responder's and initiator's static keys are known. The session is
  created only if the remote static key is trusted (`noise.rs:182-199`). Otherwise the
  link waits in `awaiting-approval` and sends nothing else (`peerLink.ts`, `onHandshakeDone`).

Transport:

- Each transport message is `plaintext + 16 bytes` of Poly1305 tag (`noise.rs:213-217`).
- The envelope overhead is 1 byte for the tag, plus 16 bytes for the AEAD tag.
- Largest envelope: 1 + 7 + 61,440 + 16 = **61,464 bytes**. That is the largest
  message the PWA sends on the data channel.
- The nonce is a counter inside the Noise state. Messages must be delivered in
  order and without loss. The data channel's reliability (section 2) provides that.

## 5. Sync messages (Yjs)

`crates/tpt-family-mesh-core/src/sync.rs:122-151`:

| Tag | Name | Body |
| --- | --- | --- |
| `0x01` | `StateVector` | Yjs state vector (the sender's `StateVector` in `yrs` encoding) |
| `0x02` | `Update` | Yjs update bytes, from `diff_since` or a live edit |

The same bytes are defined in `apps/hub/src/lib/channels.ts:15-16` (`SYNC_STATE_VECTOR`
and `SYNC_UPDATE`). An empty sync message, or an unknown tag, is an error
(`sync.rs:145-151`).

Batching windows (flush interval after the first change in a window):

| App | Core (`sync.rs:46-50`) | PWA (`channels.ts:34-40`) |
| --- | --- | --- |
| Chat (1) | 0 ms | 0 ms |
| Vault (2) | not in core | 0 ms |
| Lists (3) | 50 ms | 50 ms |
| Calendar (4) | 500 ms | 500 ms |
| Album (5) | not in core | 50 ms |

Channel 0 control messages used by the PWA (`channels.ts:19-21`):

| Tag | Name | Body |
| --- | --- | --- |
| `0x01` | heartbeat (PWA) | `[0x01, seq u32 BE]`, sent every 5,000 ms (`HEARTBEAT_MS`, `channels.ts:30`) |
| `0x10` | state-vector request | `[0x10, app channel u8, 0x01, state vector...]`: the `0x01` is the Yjs `StateVector` tag. Sent once per document when a link opens (`mesh.ts`, `requestSync`) |

The peer answers on the app channel with `[0x02, diff...]`, where the diff is the
update the requester is missing (`mesh.ts`, `onSystem`). Local edits go out as
`[0x02, update...]` on the app channel. Decision D14 in `docs/decisions.md` records
the same wire format.

**Mismatch.** The core heartbeat is tag `3`, followed by a u32 sequence (5 bytes in
total). It is defined in `crates/tpt-family-mesh-core/src/presence.rs:20-22` and
exposed to JavaScript as `encodeHeartbeat`, which emits tag 3
(`crates/tpt-family-mesh-wasm/src/lib.rs:351-358`). The PWA uses tag `0x01`. Tag
`0x01` is also `SyncMsg::StateVector` in core. The two sides do not agree. Tracked
as security-review finding X1, and as a code defect for the owner of
`presence.rs` and `channels.ts`. Do not treat either value as final until one is
chosen.

Presence timeout: 15,000 ms in both core (`presence.rs:24`, `DEFAULT_TIMEOUT_MS`) and
PWA (`channels.ts:31`, `PRESENCE_TIMEOUT_MS`).

## 6. Blob streaming (channels 5 to 15)

Chunk (`crates/tpt-family-mesh-core/src/blob.rs:20-24, 76-79, 95-119`):

```
+------------------+-------------------+-------------------+----------------------+
| blob_id          | chunk_index       | chunk_count       | data                 |
| 16 bytes         | u32 BE            | u32 BE            | up to 61,416 bytes   |
+------------------+-------------------+-------------------+----------------------+
```

- Header: 24 bytes (`CHUNK_HEADER_LEN`). Data per chunk: at most 61,416 bytes
  (`CHUNK_DATA_MAX` = 61,440 - 24).
- A 5 MiB photo splits into 86 chunks (5,000,000 bytes splits into 82). The spec's
  figure is "roughly 85".
- A receiver tracks a bitmap of missing indices (`BlobReceiver`, `blob.rs:131-200`).
  The assembled blob is checked against a SHA-256 hash before it is handed on
  (`blob.rs:214`).
- Stale transfers are removed after a timeout (`transfer.rs:92-96`, `BlobTable::sweep`).

Retransmit request (`crates/tpt-family-mesh-core/src/transfer.rs:11, 22-50`), sent on
channel 5:

```
+------------------+------------------+---------------------------------+
| blob_id          | count            | missing indices                 |
| 16 bytes         | u16 BE           | count x u32 BE                  |
+------------------+------------------+---------------------------------+
```

- At most 10,000 indices per request (`MAX_REQUEST_INDICES`). The body is at most
  40,000 bytes, which fits in one frame.
- A decode checks that the body length equals `4 * count`.

Album control messages on channel 5 (PWA, `channels.ts:26-28`): `ALBUM_FETCH` (`0x30`,
request the full-size photo) and `ALBUM_RETRANSMIT` (`0x31`). Their bodies are not
specified in the core. They are defined by the PWA's album code, which was still
changing when this was written.

## 7. Hub Mode signaling (tpt-cortex, `/mesh`)

JSON text frames over WebSocket. Source: `crates/tpt-cortex/src/protocol.rs`,
`server.rs`, `registry.rs`, `auth.rs`.

Connection flow (challenge-response, decision C2):

1. The server sends a `challenge` frame first, before it reads anything.
2. The client answers with `register`, carrying a token over that challenge's nonce.
3. The server verifies the token and replies `registered`, or `error` and close.

Client to server:

| Type | Fields | Rules |
| --- | --- | --- |
| `register` | `peer_id`, `token` | Must be the first message after the challenge, within 10 seconds of it. `token` is 64 lowercase hex characters (see Authentication) |
| `signal` | `to`, `payload` | `payload` is opaque JSON. Its serialized size is at most 32 KiB |

Server to client:

| Type | Fields | When |
| --- | --- | --- |
| `challenge` | `nonce` | First frame on every new connection. `nonce` is 64 lowercase hex characters (32 random bytes) |
| `registered` | `peer_id`, `peers` | After a successful `register` |
| `peers` | `peers` | Whenever the online list changes (sent to every other peer) |
| `signal` | `from`, `payload` | A relayed signal. The server sets `from` |
| `error` | `message` | Any rejected request, and before closing a connection |

Example frames:

```json
{"type":"challenge","nonce":"<64 lowercase hex characters>"}
{"type":"register","peer_id":"alice-phone","token":"<64 lowercase hex characters>"}
{"type":"signal","to":"bob-laptop","payload":{"kind":"offer","sdp":"v=0..."}}
{"type":"registered","peer_id":"alice-phone","peers":["bob-laptop"]}
{"type":"signal","from":"alice-phone","payload":{"kind":"offer","sdp":"v=0..."}}
{"type":"error","message":"peer offline"}
```

Limits:

| Limit | Value | Source |
| --- | --- | --- |
| Text message | 65,536 bytes (64 KiB) | `protocol.rs:18`, enforced at `server.rs:129-131` (WebSocket `max_message_size` and `max_frame_size`) |
| Signal payload | 32,768 bytes (32 KiB), serialized | `protocol.rs:20`, `protocol.rs:84-91` |
| Peer id | 1 to 64 characters, `[A-Za-z0-9_-]` | `protocol.rs:21, 63-74` |
| Register timeout | 10 seconds, counted from when the challenge is sent | `server.rs:35` |
| Peers | 64 by default (`--max-peers`) | `registry.rs:23`, `main.rs:34` |
| Outbox per connection | 64 messages. A full outbox returns "peer busy, retry" | `registry.rs:20`, `registry.rs:105-115` |
| Rate | 50 text messages per second per connection. Going over closes the connection with "rate limit exceeded" | `server.rs:37, 222-233` |

Error messages the server sends (`protocol.rs:49-54`, `server.rs`):

- `authentication failed` (bad token; the PWA stops retrying on this one)
- `register first`, `already registered`
- `peer offline`, `peer busy, retry`
- `rate limit exceeded`, `message too large` (the connection is closed)
- `replaced by a newer connection` (sent to the old connection when the same id registers again)
- `server is full`
- Protocol errors: `malformed message`, `peer id must be 1-64 characters of a-z, A-Z, 0-9, _ or -`, `signal payload too large`

Authentication (`crates/tpt-cortex/src/auth.rs`, `server.rs`). Challenge-response:

- On every new WebSocket connection, before reading anything, the server sends
  `{"type":"challenge","nonce":"<64 lowercase hex>"}`. The nonce is 32 random bytes
  from the OS CSPRNG (`getrandom`), new for each connection.
- The client sends `{"type":"register","peer_id":"<id>","token":"<token>"}`, where

  ```
  token = hex(HMAC-SHA256(key, peer_id_bytes || 0x00 || nonce_raw_bytes))
  ```

  `peer_id_bytes` is the UTF-8 peer id. `nonce_raw_bytes` is the 32 bytes that the
  nonce hex decodes to, not the hex text. Peer ids cannot contain 0x00
  (`protocol.rs`), so the separator is unambiguous. `token` is lowercase hex, 64
  characters.
- The server recomputes the token and compares it in constant time (`subtle`).
- The nonce is bound to its connection and is used once. A token made for one nonce
  is refused on any other connection, and on the same connection with any other nonce.
- The 10-second register timeout starts after the challenge is sent.
- The retired scheme, `hex(HMAC-SHA256(key, peer_id))` with no nonce, is refused.
  There is no fallback.
- `--insecure-no-auth` skips the token check. It still sends a challenge, so the
  protocol shape does not change.
- Reason: the old token had no nonce. Anyone who saw one `register` frame (for
  example in a proxy log) could register as that peer again, indefinitely. A
  per-connection nonce makes each proof good for one connection only.
- Key: at least 32 bytes. It is given as 64 hex characters in `TPT_CORTEX_KEY`, or as
  the contents of `--key-file` (`main.rs:70-86`). Surrounding whitespace is trimmed.
- The PWA computes the same token with Web Crypto in `apps/hub/src/lib/hubAuth.ts`
  (`hubToken`). A PWA that still sends a peer-id-only token is refused.

HTTP endpoints (`server.rs:69-82`):

| Request | Response |
| --- | --- |
| `GET /health` | `200`, `application/json`: `{"status":"ok","peers":<n>,"uptime_secs":<n>}` |
| `GET /mesh` with a WebSocket upgrade | `101 Switching Protocols`, then the protocol above |
| `GET /mesh` without an upgrade | `400`, "expected a websocket upgrade" |
| `GET <path>` | The PWA file under `--static-dir`, or `404` |
| any other method | `405`, "method not allowed" |

Discovery (`crates/tpt-cortex/src/discovery.rs:7, 15`): mDNS service type
`_tpt-cortex._tcp.local.`, instance `tpt-cortex`, TXT records `path=/mesh` and
`version=<crate version>`. The PWA does not browse mDNS. Nothing in `apps/hub/src`
reads it.

## 8. Magic Link (P2P Mode)

Link (`crates/tpt-family-mesh-core/src/magic_link.rs:4-9, 129-152`):

```
<base>#join=<payload>
```

- `<base>` is `${location.origin}/` in the PWA (`apps/hub/src/lib/mesh.ts:877`), for example
  `https://family.lan/`. The core checks that the base starts with `http://` or
  `https://`, has no `#`, and has no whitespace (`magic_link.rs:114-126`).
  `decode` does not check the base. It only reads the fragment.
- `<payload>` = `base64url_nopad( deflate_raw( kind || sdp ) )`.
- `kind` is one byte: `o` for an offer, `a` for an answer (`magic_link.rs:36-41`).
- Compression is raw deflate (no zlib header) at the best level (`magic_link.rs:136`,
  flate2). The PWA encodes with the wasm function `magicLinkEncode`, so it does not use
  pako. Decision D8 explains the change.
- Base64 is the URL-safe alphabet without padding (`magic_link.rs:17, 141`).

Limits:

| Limit | Value | Source |
| --- | --- | --- |
| SDP | at most 16,384 bytes (16 KiB) | `magic_link.rs:24` |
| Payload (base64 characters) | at most 16,384 characters | `magic_link.rs:26, 156-158` |
| Decompressed size | at most 16,384 + 1 bytes. Reaching the limit is an error | `magic_link.rs:163-173` |

SDP validation (`magic_link.rs:86-112`): must not be empty; must start with `v=0`;
only printable ASCII and CR/LF; every non-empty line must be `x=...` with a single
lowercase key letter; must contain `m=application`.

Decoding errors (`magic_link.rs:29-66`): `BadBase`, `BadSdp`, `NoFragment`,
`PayloadTooLarge`, `BadBase64`, `BadCompression`, `BadKind`.

Payload size in practice was not measured in this review.

## 9. Vault entry binding (tpt-vault)

Source: `crates/tpt-family-mesh-core/src/vault.rs`, `VaultKey::seal_with_aad` and
`open_with_aad`. The sealed format is `nonce (24) || ciphertext || tag (16)`, XChaCha20-Poly1305.
The key comes from Argon2id (section 5 of the spec, `derive_key`).

Associated data (AAD) rule. Each sealed item is sealed with AAD and must be opened
with the same AAD. The AEAD authenticates the AAD without storing it. So a sealed item
moved to another entry id fails to open.

| Sealed item | AAD |
| --- | --- |
| Vault entry | UTF-8 bytes of the entry id |
| Vault check record | UTF-8 bytes of `tpt-vault-check` |

An empty AAD gives the same bytes as the no-AAD `seal` and `open` functions, which
remain as wrappers. The wasm module exposes `VaultKey.sealAad(plaintext, aad)` and
`VaultKey.openAad(sealed, aad)`, alongside the existing `seal` and `open`.

Note: `passphrase::reencrypt_all` takes no AAD. Items sealed with AAD must be
re-encrypted with their AAD, which the current function cannot do.

## Where to look when a number changes

| Concept | File |
| --- | --- |
| Frame header and limits | `crates/tpt-family-mesh-core/src/lib.rs` |
| Scheduler weights | `crates/tpt-family-mesh-core/src/scheduler.rs` |
| Blob chunk and retransmit | `crates/tpt-family-mesh-core/src/blob.rs`, `transfer.rs` |
| Sync tags and batching | `crates/tpt-family-mesh-core/src/sync.rs`, `apps/hub/src/lib/channels.ts` |
| Noise envelope | `apps/hub/src/lib/peerLink.ts`, `crates/tpt-family-mesh-core/src/noise.rs` |
| Hub protocol | `crates/tpt-cortex/src/protocol.rs`, `server.rs`, `registry.rs`, `auth.rs` |
| Magic Link | `crates/tpt-family-mesh-core/src/magic_link.rs` |
