# Security review (Phase 11)

Status: review snapshot, 2026-12-07. Reviewer: automated read of the working tree
plus the audit commands in `docs/dependency-audit.md`. This is not an external
review. Phase 11 still lists "External review of the crypto code" as open, and
that is still required before relying on vault data.

The working tree was changing while this review was written. Other agents edited
`apps/hub/src/lib/peerLink.ts`, `mesh.ts`, `store.ts`, `views/Connect.svelte`, and
added `presence.rs`. Line numbers below refer to the state at the time of
writing. Re-check them before acting on a finding.

## How to read the severity

| Level | Meaning |
| --- | --- |
| High | Breaks a stated security property in a default or documented setup, or exposes a long-lived credential |
| Medium | Breaks a property under a realistic condition, or weakens defence in depth in a way a family could hit |
| Low | Hardening, or a risk that needs an unusual condition (local access, weak operator choice) |
| Info | Verified as correct, or a note for future changes. No action required |

A "Verified" item is one I checked in the code and found correct. The checks are
listed so a later reviewer can repeat them.

## Summary of top findings

| ID | Severity | Where | Finding |
| --- | --- | --- | --- |
| C1 | High | `crates/tpt-cortex/src/main.rs:30,42` | Default bind is `0.0.0.0:9911`, plain HTTP on every interface. The design (D2) puts Caddy in front, so the default exposes the replayable token in cleartext |
| N4 | Medium | `apps/hub/src/lib/mesh.ts:413-423`, `views/Settings.svelte:59` | Revocation is local to each device. A lost device stays trusted on every peer that has not revoked it, and such a peer accepts it without a prompt (`peerLink.ts:198-199`) |
| C2 | Medium (High without TLS) | `crates/tpt-cortex/src/auth.rs:58-68`, `apps/hub/src/lib/hubClient.ts:62-64` | Registration token is a static HMAC of the peer id. It has no nonce, so a captured token replays forever |
| C3 | Medium | `crates/tpt-cortex/src/server.rs:51-67` | No cap on concurrent connections before authentication. A LAN host can exhaust tasks and memory |
| S6 | Medium | `apps/hub/src/lib/syncDoc.ts:92`, `store.ts:69-70` | Only the vault document is encrypted at rest. Chat, lists, calendar and album documents are plaintext in IndexedDB. D9 says otherwise and must be corrected |
| V4 | Medium | `crates/tpt-family-mesh-core/src/passphrase.rs:31-82` | The strength check does not estimate entropy. "Strong" overstates what a 16-character mixed passphrase gives |
| X1 | Medium | `apps/hub/src/lib/channels.ts:19`, `crates/tpt-family-mesh-core/src/presence.rs:20` | Heartbeat tag mismatch on channel 0 (0x01 in the PWA, 3 in core). 0x01 is also `SyncMsg::StateVector` |
| X2 | Medium (CI) | `crates/tpt-family-mesh-wasm/Cargo.toml:15` | Path dependency without a version makes cargo-deny fail (`wildcard`) and blocks publishing |

## (a) Noise XX usage and key lifecycle

Files: `crates/tpt-family-mesh-core/src/noise.rs`, `crates/tpt-family-mesh-wasm/src/lib.rs`,
`apps/hub/src/lib/peerLink.ts`, `apps/hub/src/lib/store.ts`.

### What is correct (Verified)

- Pattern is `Noise_XX_25519_ChaChaPoly_BLAKE2s` (noise.rs:11), which is the pattern
  the spec names. The backend is snow 0.9.7 with `default-resolver` and no `ring`.
- Both static keys are exchanged, and the initiator must send first. Step ordering
  is enforced by `write()` and `read()` (noise.rs:141-169). Out-of-order calls
  return `WrongStep`. There is a test for it.
- The approval gate works as described. `finish()` checks `PeerTrust` (noise.rs:182-199).
  The PWA sends nothing on the channel until the key is trusted (peerLink.ts:198-203,
  `awaiting-approval`). Session creation happens only in `finishHandshake`
  (peerLink.ts:216). Application data is rejected before a session exists
  (peerLink.ts `onData`, the "transport message before handshake" branch).
- A MITM with an unpinned key is rejected (test `mitm_with_unpinned_key_is_rejected`,
  noise.rs:273-290). A revoked peer is rejected (noise.rs:316-327). Fresh sessions use
  fresh ephemerals (noise.rs:330-339).
- The data channel is created `ordered: true` (peerLink.ts:77). Noise transport
  messages carry an implicit counter nonce, so reordering or loss would fail
  decryption. Reliable, ordered delivery is therefore required, and it is present.
- Private keys are never logged. `Identity` has a redacting `Debug` (noise.rs:69-77).
  No type holding key material derives `Serialize`. No `println!`, `dbg!`, or
  `tracing` call in the crates prints a key. The PWA's six `console` calls log link,
  channel, or album error objects, and none prints a key (see S10).

### Findings

**N1 Low. Private key not zeroized.** `noise.rs:44-46` stores the private key in a
plain `Vec<u8>`, with no `Zeroize` or `Drop`. `private_key()` returns `&[u8]`
(noise.rs:56), and the wasm binding returns a fresh `Vec<u8>` to JavaScript
(`tpt-family-mesh-wasm/src/lib.rs:107-109`). Snow's internal copies are not zeroized
by this crate either.
Impact: key bytes can remain in freed memory. JavaScript cannot zeroize its values
at all, so the browser side is the weaker boundary anyway.
Fix: hold the key in `zeroize::Zeroizing<Vec<u8>>` on the Rust side. Keep the copy to
JavaScript as small as possible, and document that it exists.

**N3 Medium (accepted, D9). Identity private key stored unencrypted in IndexedDB.**
`store.ts:53` saves `{public, private}` under key `identity`. This is the decision
recorded in D9. The residual risk is that a copy of the browser profile impersonates
the device. Mitigation depends on revocation (N4). D9 is correct about the design
trade-off, and the text is fine.

**N4 Medium (operational, was High at first read). Revocation is per device.**
`mesh.ts:413-423` implements `revoke(hex)`. It removes the key from the trust list,
drops live links with that key, and deletes the label mapping. At first search
during this review no UI called it. Later in the review `views/Settings.svelte:59`
gained a "Trusted devices" list with a Revoke button (`data-testid="trust-revoke"`).
So the control exists, but its effect is local.
Impact: revoking a lost device on one peer does not stop it on the others. Each
device that still trusts the key accepts it without a prompt (`peerLink.ts:198-199`),
so a lost device can keep joining through any peer that has not revoked it. Revoking
on the hub does not help either, because the hub only relays and does not hold trust.
Fix: the runbook must say "revoke on every remaining device" (done in
`docs/backup-and-recovery.md`). A later change could make revocation propagate over
the mesh, but that is a design decision for the owner, and it needs care because a
revoked peer can be offline when the message is sent.

**N5 Info. Trust is pin-on-approve, with no expiry.** `PeerTrust` only grows
(noise.rs:91-100). Approval is per key. There is a key-change warning keyed by
the user-facing label (`logic.ts:26-32`, shown in `App.svelte` as `key-changed`). That
warning only appears when a label is reused. A device that changes its key under a
new label gets no warning. This is a usability gap, not a bug.

**N6 Info. Transport depends on ordered reliable delivery.** Any future change that
makes the `mesh` data channel unordered or unreliable breaks Noise transport
decryption. The current code is safe. A guard test or comment at `peerLink.ts:77`
would stop a silent regression.

**N7 Info. No channel binding between Noise and DTLS.** The Noise handshake hash is
not bound to the DTLS session. For confidentiality this does not matter. Noise XX
requires both static keys in the DH chain, so a relaying attacker learns nothing
and can only cause a failed handshake. A future protocol that needs to bind app
identity to the transport should use the Noise handshake hash.

**N8 Info. Handshake buffers are fixed at 64 KiB per message** (noise.rs:149, 165).
This allocates per handshake step, which is harmless at family scale.

## (b) Vault crypto (vault.rs, passphrase.rs)

Files: `crates/tpt-family-mesh-core/src/vault.rs`, `crates/tpt-family-mesh-core/src/passphrase.rs`,
`crates/tpt-family-mesh-wasm/src/lib.rs:233-265`, `apps/hub/src/lib/vault.ts`.

### What is correct (Verified)

- **Nonces.** Each `seal` draws a fresh 24-byte nonce from `getrandom` (vault.rs:89-100).
  XChaCha20's 192-bit nonce makes random collisions negligible at this volume. The
  test `nonces_are_unique_per_message` checks 200 seals.
- **Salt.** 16 bytes from `getrandom` (vault.rs:70-74). The salt is per vault and
  stored in the synced Yjs document (`vault.ts:70`). Salt secrecy is not required, and
  a fresh salt is generated for each `setup`.
- **Argon2id parameters.** m = 19 MiB, t = 2, p = 1, version 0x13 (vault.rs:22-24,
  80). This matches the OWASP minimum for Argon2id. It is memory-hard, not a
  strength claim. The phone timing in Phase 7 is still open.
- **Tamper and wrong-key errors** are one error value (`VaultError::Decrypt`,
  vault.rs:34-36), so there is no oracle between them.
- **Key zeroization.** `VaultKey` implements `Drop` with `zeroize` (vault.rs:55-61) and
  a redacting `Debug` (vault.rs:63-67). The PWA calls `key.free()` on lock
  (`vault.ts:94`), which runs the Rust `Drop`.
- **The vault never writes a key.** No function in `vault.rs` or `passphrase.rs`
  writes to disk, storage, or a log.

### Findings

**V1 Info. Vault verification is by a stored check blob.** `vault.ts:70-82` stores
`check`, an AEAD ciphertext of a known plaintext, in the synced document. Any approved
peer can therefore run offline guesses against the passphrase, with the salt and
check blob as the oracle input. Argon2id slows each guess but does not prevent it.
The passphrase is the only real defence, which is what the spec says (section 5.2).

**V2 Medium. Strength check overstates "Strong".** `passphrase.rs:31-82` is a
heuristic. A passphrase is "Strong" when it is 16 characters or longer, mixes at least
three character classes, and matches none of the warnings. It does not estimate
entropy. The common-word list has 10 entries (`passphrase.rs:12-15`). A 16-character
passphrase built from a few dictionary words with one digit and one symbol passes.
Fix: estimate entropy (a zxcvbn-style estimator is MIT-licensed). Tie the label to
an estimated guess count, and keep the warning text honest.

**V3 Low. No associated data in the AEAD.** `seal` and `open` pass no AAD
(vault.rs:89-112). A sealed item is therefore not bound to its entry id or vault id.
A peer that can write the document can swap ciphertexts between entries, or put back
an older one, and decryption still succeeds. Confidentiality holds. Integrity of
binding and freshness does not.
Fix: pass the entry id (and a schema version) as AAD in `seal` and `open`, and bump the
format when it changes.

**V4 Low. Key material is not fully zeroized.** Specifically:
- `derive_key` copies the 32-byte array into `VaultKey` (vault.rs:81-85). The local
  `out` is `Copy` and remains on the stack unzeroed.
- `XChaCha20Poly1305::new(&key.0)` builds a cipher copy of the key on each call
  (vault.rs:90, 108). It is not zeroized.
- The Argon2 working memory is not zeroized.
- The passphrase enters as a JavaScript string (`wasm lib.rs:247`). JavaScript strings
  are immutable, so neither the JS nor the wasm copy can be wiped.
Fix: wrap intermediates in `Zeroizing`. Enable the `zeroize` feature of the AEAD crate
if the version in the lock supports it. Document that the passphrase cannot be wiped
on the JavaScript side.

**V5 Low. Passphrase is not normalized.** Keys are derived from the UTF-8 bytes of the
passphrase (vault.rs:77-86, `as_bytes`). No Unicode normalization (NFC) is applied.
On phones, the same visible passphrase can produce different bytes depending on the
keyboard. This is a lock-out risk, not a confidentiality risk.
Fix: normalize to NFC in the PWA before derivation. Do this before any real data is
sealed, because it changes the key.

**V6 Info. Error mapping on encrypt.** `seal` maps an encryption failure to
`VaultError::Decrypt` (vault.rs:93-95). The message is misleading. Harmless.

**V7 Info. Re-encryption is not atomic in the core.** `reencrypt_all`
(passphrase.rs:99-111) returns a new vector, and the caller must write it atomically.
This is documented in the function comment. The plaintext returned by `open` is not
zeroized before it is dropped.

**V8 Info. Auto-lock.** The vault locks after 5 minutes (`vault.ts:11`) and the key is
freed on lock (`vault.ts:92-96`). A locked vault therefore holds no key in wasm memory.
JavaScript caches of decrypted entries, if any are kept, are outside this boundary.

## (c) tpt-cortex

Files: `crates/tpt-cortex/src/auth.rs`, `server.rs`, `registry.rs`, `protocol.rs`,
`static_files.rs`, `main.rs`, `discovery.rs`.

### What is correct (Verified)

- **Token comparison is constant-time.** `auth.rs:65-68` uses `subtle::ConstantTimeEq`.
  Only the length of the fixed-size hex output can leak, and that length is public.
- **Token derivation.** `hex(HMAC-SHA256(key, peer_id))` (auth.rs:58-62). The key is
  never sent. The token is bound to the peer id (test `token_is_bound_to_peer_id`).
- **Peer id validation** runs before the token is checked. The id is restricted to
  1-64 characters of `[A-Za-z0-9_-]` (`protocol.rs:63-74`). Log injection through a
  peer id is therefore not possible.
- **Input limits.** Text messages are capped at 64 KiB at parse time
  (`protocol.rs:77-80`) and at the WebSocket layer (`server.rs:129-131`, both
  `max_message_size` and `max_frame_size`). Signal payloads are capped at 32 KiB
  (`protocol.rs:84-91`). Malformed JSON is rejected (`protocol.rs:81`).
- **The first message must be `register`**, within 10 seconds (`server.rs:35, 161`).
  Any other first message gets "register first" (`server.rs:180-184`).
- **Traversal guard.** `static_files.rs:9-32` accepts only `Component::Normal`
  segments, so `..`, roots, and drive prefixes are rejected. It then canonicalizes and
  checks `starts_with(canonical_root)`, which also defeats symlinks that point out of
  the root. Percent-encoded dots are treated as literal names (`%2e%2e` is a file
  name, not a traversal). The unit tests cover these cases.
- **Error messages do not leak.** Pre-auth replies are fixed strings:
  "authentication failed", "register first", and protocol errors such as "malformed
  message" (`server.rs:174, 182, 188`, `protocol.rs:49-54`). None reveals whether a
  peer id exists or what was wrong with a token.
- **Logging.** The tracing calls are `main.rs:81,107,115,123,132,151,155`,
  `server.rs:54,63,140,172,204,231,253`. None logs a token, a key, an SDP, or a signal
  payload. Peer ids are logged at info (`server.rs:204,253`). Client socket addresses
  are logged at debug (`server.rs:54,63`).
- **No `X-Forwarded-For` trust.** The server does not read forwarded headers, so a
  client cannot spoof its address through the proxy. The side effect is that every
  client looks like the proxy's address (see C3 and the note below).
- **Peer relay sets `from`.** The server writes `from` itself (`registry.rs:105-115`),
  so a client cannot forge the sender field.
- **Registration replaces an older connection for the same id** (`registry.rs:72-85`).
  This is intentional (see the comment at `registry.rs:4-8`). The consequence is C6.

### Findings

**C1 High. Default bind exposes plain HTTP and the replayable token on every interface.**
`main.rs:30` documents the default `0.0.0.0:9911`, and `main.rs:42` sets it. The
Caddy example (D2) reverse-proxies to `127.0.0.1:9911`, but nothing forces the cortex
to bind there. An operator who starts it without `--bind` exposes the registration
token (C2), the signal payloads (SDP with LAN addresses), and the health endpoint
on plain HTTP to the whole LAN. TLS only protects the path through Caddy.
Fix: default `--bind` to `127.0.0.1:9911`, and require an explicit flag to bind to
other addresses. Print a warning when a non-loopback address is used. Until then,
`docs/install.md` tells the operator to pass `--bind 127.0.0.1:9911`.

**C2 Medium (High without TLS). The registration token is a static bearer token.**
`auth.rs:58-62` computes `HMAC(key, peer_id)`, and the client sends it on every
connection (`hubClient.ts:62-64`). There is no server nonce or timestamp, so a token
captured once works forever for that peer id. Over plain HTTP (C1) any LAN observer
can capture it. Over TLS, the token is readable only by whoever can read the
connection's plaintext at the proxy or on a device. Proxy access logs do not record the
WebSocket body, so the token is not expected to appear in them (C15).
Impact: impersonation of a peer id on the hub (receiving signals meant for that id,
and appearing in the peer list). Data still needs Noise approval, so the exposure is
limited to social engineering of the approval prompt and to denial of service.
Fix: challenge-response. The server sends a random nonce after connect, and the client
returns `HMAC(key, nonce || peer_id)`. This changes the protocol, so it is a
pre-release fix.

**C3 Medium. No cap on concurrent connections before authentication.** `server.rs:51-67`
spawns a task for every accepted TCP connection and has no global or per-address
limit. Each unauthenticated socket can wait up to 10 seconds for `register`
(`server.rs:161`). A LAN host can open many sockets. The per-connection rate limit
(C5) only applies after registration. Behind Caddy, every client shares one source
address, so a limit at the proxy would have to be per-IP at Caddy.
Fix: a global cap on open sockets, a per-address cap at the cortex (once the address
is known), and a cap on pre-auth sockets specifically. Failed registrations could
also be delayed.

**C4 Low. No HTTP header-read timeout is configured.** `server.rs:58-61` builds
`http1::Builder` with no timer and no header read timeout. A client that sends
headers one byte at a time can hold a connection open. I did not confirm hyper 1.13's
default for this setting. Check the locked version's documentation before treating
this as confirmed.
Fix: set a timer and an explicit header read timeout on the builder.

**C5 Low. Rate limit counts only text frames.** `server.rs:215-233`: binary frames hit
`continue` (`server.rs:219`) before the counter is incremented. Binary messages are
still bounded by the 64 KiB limit, so the impact is CPU use, not memory.
Fix: count every data frame.

**C6 Low. A replaced connection stays open and can still send as the peer id.**
`registry.rs:80-85` notifies the old connection with "replaced by a newer connection"
but does not close it. The old session's loop keeps running and calls
`relay(&peer_id, ...)` (`server.rs:237`), which uses the id, not the session. Two
sockets can therefore send as the same peer until the old one closes. Everything
that can do this already holds a valid token, so the exposure is small.
Fix: give each session a cancellation signal that its loop observes.

**C7 Info. No `Origin` check on `/mesh`** (`server.rs:110-151`). A page on another
origin can open the socket. It cannot send a valid `register` because it does not know
the family key, so the risk is negligible. Adding an Origin allow-list is cheap
defence in depth.

**C8 Low. Key handling.** `Authenticator` holds the key in a `Vec<u8>` with no
zeroization, and derives `Clone` (`auth.rs:16-19`). `Config` in `main.rs:16-20`
derives `Debug` and contains `key_hex: Option<String>`. Nothing prints `Config` today
(checked), but a later `{:?}` would leak the key. The same risk applies to the
environment variable, which is visible to processes running as the same user
(`main.rs:44`).
Fix: `Zeroizing` for the key, and a manual `Debug` for `Config` that redacts the key.

**C9 Low. Key strength is checked only by length.** `auth.rs:45-50` accepts any 32
bytes, including all zeros. The strength of the family key depends entirely on how
the operator generated it. `docs/install.md` gives a CSPRNG command. The server
cannot enforce it.
Fix: reject all-zero and single-byte-repeated keys, and warn on low-entropy keys.

**C10 Low. Key file permissions are not checked.** `main.rs:71-77` reads the key file
without checking who can read it. On Unix a group- or world-readable file would be
accepted silently. On Windows the ACL is not checked either.
Fix: warn when the file is readable by others (Unix mode check). Document the ACL
step on Windows (`docs/install.md`).

**C11 Low. Health endpoint is unauthenticated** (`server.rs:84-95`). It returns the
online peer count and uptime. This is minor information, but it is reachable by any
LAN host, and on plain HTTP (C1) it is reachable without TLS.

**C12 Low. Static files are served without security headers when the proxy is not
in use.** `server.rs:97-108` reads each file whole into memory with `tokio::fs::read`
(`server.rs:102`) and sets only `content-type` and `cache-control`. The CSP,
`X-Content-Type-Options`, `Referrer-Policy`, and HSTS in `deploy/Caddyfile.example:22-27`
are absent from the cortex. This is acceptable only when the proxy is in front
(see C1).

**C13 Info. Registration replaces a device.** Anyone with a valid token can kick off
the device that holds that peer id (`registry.rs:72-85`). This is accepted in the
code comments. It is a denial-of-service path inside the family.

**C14 Info. mDNS.** `discovery.rs:12-20` announces `_tpt-cortex._tcp.local.` with the
path and version, and `discovery.rs:22-29` puts the computer name (from
`COMPUTERNAME` or `HOSTNAME`) into the mDNS host. Any LAN host can announce a
fake service. The PWA does not browse mDNS (I searched `apps/hub/src` and found no
reference), so spoofing has no effect today. D5 says the PWA reads the service
through the Hub, but that is not implemented.

**C15 Info. TLS assumptions.** TLS is the proxy's job (D2). The cortex assumes the
proxy is the only path to port 9911, which is C1. It also assumes the proxy does not
log the URL path or query with tokens. Tokens are sent in the message body, not in
the URL (`hubClient.ts:64`), so ordinary proxy access logs do not contain them. A
future change that moves a token into a URL would leak it into proxy logs.

## (d) Secrets in logs, URLs and storage

What I searched: every `tracing::` and `println!`/`eprintln!`/`dbg!` call in
`crates/`; every `console.` call, `localStorage`, `indexedDB`, `location.` and
`history.` use in `apps/hub/src` (excluding the generated wasm glue).

| Item | Where it lives | Risk | Finding |
| --- | --- | --- | --- |
| Family key | `localStorage` `tpt.familyKey` (`store.ts:81-86`) | Readable by any script on the origin. The CSP and the lack of third-party scripts are the protection (D10, D11) | S4 Medium (accepted) |
| Noise private key | IndexedDB `identity` (`store.ts:53`) | Plaintext. D9 | N3 Medium (accepted) |
| Trust list (public keys) | IndexedDB `trusted` (`store.ts:59`) | Not secret, but whoever can write it can add trust | S8 Low |
| Label to key map | IndexedDB `labelKeys` (`store.ts:64-65`) | Not secret. Reveals who is in the family | S7 Low |
| Yjs documents, chat, lists, calendar, album | IndexedDB `doc:<channel>` (`store.ts:69-70`, `syncDoc.ts:37,92`) | Plaintext family data at rest | S6 Medium |
| Vault document | IndexedDB `doc:2` | Ciphertext only, plus the salt and check blob (`vault.ts:70-71`) | Verified, see V1 |
| Device name, mode | `localStorage` `tpt.peerId`, `tpt.mode` | Not secret | Info |
| Hub token | Message body of `register` (`hubClient.ts:62-64`) | Replayable (C2). Not in a URL, not logged | C2 |
| Magic Link | URL fragment `#join=` (`mesh.ts:364,378`, `views/Connect.svelte:13`) | Carries SDP. See S3 | S3 Low |
| Server log | `tracing` calls | Peer ids and client addresses at debug. No tokens, keys, or SDP | Verified |

**S3 Low. Magic Link fragments carry SDP and stay in browser history.** The payload
is the compressed SDP, which contains the DTLS fingerprint, ICE username fragment and
password, and LAN host candidates (`magic_link.rs:4-9`). A fragment is not sent to the
server and is not included in `Referer`. It remains in the browser's history, in
the address bar, and in any clipboard or messaging app the link passes through. The
PWA does not clear it: `views/Connect.svelte:13` copies `location.href` into the
input, and I found no `history.replaceState` anywhere in `apps/hub/src`.
Impact: a person who later sees the history learns the LAN address and the DTLS
fingerprint of an offer. They cannot get keys. A stolen offer can still be used to
start a handshake, but it then needs Noise approval.
Fix: after reading the fragment, call `history.replaceState` to remove it. Tell
users that invite links are not secret.

**S4 Medium (accepted, D10). Family key in localStorage.** Anyone who can run script on
the origin can read it. With it, that person can compute a valid registration token for any
peer id, without capturing one from the network. The approval gate still stops data flow
to an unapproved device. D10 and D11 describe this trade-off, and the CSP is the control that
matters.

**S6 Medium. Plaintext family documents in IndexedDB.** `syncDoc.ts:92` saves each
document's full update bytes with `docStore.save`. For channels 1, 3, 4 and 5 (chat,
lists, calendar, album) those bytes are plaintext. Only channel 2 (the vault) holds
ciphertext, as `vault.ts:1-4` says. D9 says: "Family data at rest is encrypted
separately, in the vault". That is accurate only for the vault. Either the decision
text must be corrected, or the other documents must be encrypted at rest.
This is the most important correction to make before 0.2.0, because family members
reading D9 will assume more protection than exists.

**S7 Low.** The label map (`labelKeys`) records the name each person gave a device
and its key. Not secret, but it reveals the family's device list to anyone with the
profile.

**S8 Low.** The trust list is stored unauthenticated in IndexedDB. Anyone who can write
to that database can pin a key. This needs the same local access as stealing the
identity key, so the impact is the same as N3.

**S9 Info.** The 5-minute vault lock frees the wasm key (`vault.ts:92-96`). Decrypted
entries cached in JavaScript are not covered by that lock. The PWA code I read does
not keep them, but a later change could.

**S10 Info.** The PWA has six `console` calls. Each logs an identifier (a link id, a
channel number, or an album) with an error object:
`album.ts:183` (`console.error`), `mesh.ts:769` (`console.warn`, send failure),
`mesh.ts:798` (`console.warn`, sync request failure), `mesh.ts:835` (`console.error`,
frame failure), `peerLink.ts:282` (`console.error`, link failure), and
`syncDoc.ts:93` (`console.error`, save failure). The error objects come from snow, from
wasm, or from the browser. None is expected to carry key material or a token. The
browser console is visible to anyone who can open the developer tools on the device.

## Cross-cutting findings

**X1 Medium. Heartbeat tag mismatch on channel 0.** `channels.ts:19` defines
`SYS_HEARTBEAT = 0x01`, and `peerLink.ts` sends heartbeats with that byte (the
heartbeat body is `[0x01, seq u32 BE]`). Core `presence.rs:20` defines
`TAG_HEARTBEAT = 3`, and its module comment says the tag "never collides" with sync
tags 1 and 2. The PWA byte 0x01 is `SyncMsg::StateVector` (`sync.rs:130`) on the same
channel 0. The wasm binding `encodeHeartbeat` emits tag 3 (`tpt-family-mesh-wasm/src/lib.rs:351-358`),
and its `decodeHeartbeat` throws on any other tag. A PWA heartbeat, tag 0x01, is
therefore rejected by the core decoder, and a receiver that dispatches channel-0
messages by tag would read it as a state vector. The code is owned by
another agent. Fix: pick one value (the core comment says 3) and use it in both
places. Add a cross-language test.

**X2 Medium (CI). cargo-deny wildcard error.** `crates/tpt-family-mesh-wasm/Cargo.toml:15`
declares `tpt-family-mesh-core = { path = "../tpt-family-mesh-core" }` with no version.
cargo-deny reports `error[wildcard]`, and the `bans` check fails. The same change is
needed before any crates.io publish, because crates.io requires a version on every
dependency. Fix: add `version = "0.2.0-dev"` to the path dependency, or set
`allow-wildcard-paths = true` in `deny.toml`. The first is the better choice. The
file is not mine to edit.

**X3 Info. Advisories in shipped crates.** `curve25519-dalek` 4.1.3 (RUSTSEC-2026-0620,
through `snow`) and `smallstr` 0.3.1 (RUSTSEC-2026-0215, through `yrs`) are in the
shipped core and wasm crates. Details and applicability are in
`docs/dependency-audit.md`.

## Checked, no finding

- Frame decoder: bounds checked before every slice (`lib.rs:241-268`). Max payload
  is 60 KiB and is enforced on encode and decode. Fuzz-style smoke tests exist
  (`crates/tpt-family-mesh-core/tests/decoder_smoke.rs`).
- Magic Link decoder: input length is capped before decoding (`magic_link.rs:155-158`).
  Decompression is capped at 16 KiB plus one byte (`magic_link.rs:163-173`), so a bomb
  cannot grow memory. SDP shape is validated (`magic_link.rs:86-112`).
- Blob chunk and retransmit parsers check lengths before reading indices
  (`blob.rs:95-119`, `transfer.rs:35-50`). The retransmit index count is capped at
  10,000 (`transfer.rs:11`).
- CSP in `apps/hub/index.html:10-17` and the header in `deploy/Caddyfile.example:27`
  match, except that the meta tag omits `frame-ancestors`, which browsers ignore in a
  meta tag. The header version covers it.
- No raw HTML sinks in `apps/hub/src` at review time: a grep for `innerHTML`,
  `{@html`, `insertAdjacentHTML`, `outerHTML` and `document.write` returned nothing.
  I did not check every template binding, so a full XSS review of the views is still open.

## Not reviewed

- Browser behaviour on iOS and Android (Phase 9 is open).
- Argon2 timing on a low-end phone (Phase 7 is open).
- `apps/hub/src/lib/album.ts`, `apps/hub/src/lib/logic.ts`, and `views/*.svelte` in
  detail. They were changing while this review was written. The album path, which
  handles EXIF and blobs, needs its own pass.
- Cross-engine Yjs behaviour (Phase 5 is open).
- Any external cryptographic review.
