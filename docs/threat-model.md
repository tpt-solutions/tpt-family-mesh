# Threat model

Status: 2026-12-07. This model describes the design in `spec.txt` as implemented at this
snapshot. The findings it refers to are in `docs/security-review.md`. The decisions
are in `docs/decisions.md`. Nothing here has been checked by an external reviewer (todo
Phase 11, "External review of the crypto code", is open).

## Scope and goals

A family runs a private mesh on a home network. Devices (phones and laptops) run the
Hub PWA. A small server, tpt-cortex, behind Caddy, helps them find each other. Family
members share chat, lists, a calendar, an album, and a vault of secrets (for example Wi-Fi
passwords).

The goals, in order:

1. Only family devices that a person has approved receive family data.
2. A person who is not in the family cannot read family data, even on the same network.
3. A lost or stolen device does not give its finder the vault, once the family has
   removed it.
4. The server does not hold family data.

Out of scope: a compromised operating system or browser, malware on a device that can
read the screen or the keyboard, and physical coercion of a family member.

## Assets

| ID | Asset | Where it is | Why it matters |
| --- | --- | --- | --- |
| A1 | Family key (32 bytes, shown as 64 hex characters) | Server key file or `TPT_CORTEX_KEY`; localStorage on each device (`tpt.familyKey`, D10) | Registers as any peer id on the hub. Shared by every family member |
| A2 | Device identity private key (Noise static key) | IndexedDB `kv`/`identity`, unencrypted (D9) | Impersonates the device to its peers |
| A3 | Trusted-key list | IndexedDB `kv`/`trusted` | Decides which devices get family data without a prompt. Its integrity matters |
| A4 | Family documents: chat, lists, calendar, album metadata and photos | Yjs documents in IndexedDB (`doc:1`, `doc:3`, `doc:4`, `doc:5`), and on every peer | Private family content. Stored unencrypted (security review S6) |
| A5 | Vault entries | Yjs document `doc:2`, as ciphertext, on every device | Secrets such as Wi-Fi passwords |
| A6 | Vault passphrase | In people's memory or written down. Held in JS and wasm memory while the vault is open | The only key to A5. Losing it loses A5 |
| A7 | Vault key (derived) | Wasm memory while unlocked. Freed on lock (`vault.ts:92-96`) | Decrypts A5 |
| A8 | Presence and identity metadata: device names, online times, peer ids | Hub memory and logs; peer lists; IndexedDB `labelKeys` | Reveals who is in the family and when devices are on |
| A9 | Availability of the hub and the mesh | Server and devices | Family cannot communicate if it is lost |
| A10 | Integrity of the PWA code | The server serves it; devices cache it through the service worker | Code that runs on every device |
| A11 | Caddy's local root certificate and its private key | Caddy's data directory on the server; installed on each device | Devices trust any certificate that root signs |
| A12 | Magic Link contents (SDP: LAN addresses, DTLS fingerprint, ICE credentials) | URL fragment, in browser history and in messages | Helps an attacker locate devices. Not a key |

## Actors

| Actor | Can do | Cannot do (with the controls) | Residual exposure |
| --- | --- | --- | --- |
| **Malicious peer on the mesh** (an unapproved device, or one that reaches the approval block) | Make a Noise handshake. Show an approval prompt. Send bytes that are not valid frames. Send many handshakes | Receive any family data before a person approves its key (approval gate, D9 and the Noise gate). Break the Noise session. Read vault entries | A person may approve the wrong key (R7). Flooding the approval queue. A malicious approved peer reads all family documents it syncs, and can see vault ciphertext to attempt offline guessing (R4) |
| **Network attacker on the LAN** (passive or active, on the home Wi-Fi) | Observe traffic. Replay captured hub tokens if the hub is on plain HTTP (C1, C2). Drop or reorder packets. Spoof mDNS (no effect today, C14) | Read WebRTC traffic (DTLS and Noise). Read the hub's TLS traffic when Caddy is used (D2). Forge a session with an approved key | Hub token replay (R6). Denial of service on the hub and mesh (R8). Without TLS, the token and the signaling are readable |
| **Stolen or seized device** | Read IndexedDB and localStorage: the identity key, the family key, trusted keys, Yjs documents, and vault ciphertext. Try offline guesses on the vault passphrase. Use the device's identity to connect to any peer that still trusts it | Read vault plaintext without the passphrase. Reach the vault if locked and the key is freed | Impersonation until every peer revokes the key (R2). Plaintext family documents (R3). Vault guessing if the passphrase is weak (R4). If the vault was open at seizure, its key may still be in memory (R10) |
| **Compromised hub operator** (whoever runs tpt-cortex and Caddy, or has their access) | See peer ids, online times, and signal metadata. Hold the family key, so can register as any peer id and take over an online id (C13). **Serve different PWA code to devices** (A10). Block or delay the service | Decrypt WebRTC traffic. Read chat or vault data from the server, which holds none. Make a new device join without a person approving its key | Full compromise of any device that loads new PWA code from the operator (R1). This is the largest residual risk. The project has no signed or pinned builds |
| **Curious family member with the family key** | Register as any peer id. See the peer list and signals addressed to others. Take over an online device's id, which cuts that device off from the hub (C13). Set up an approval prompt for a device of their own | Receive family documents from a peer that does not approve their key. Read vault ciphertext unless they are already an approved peer | Denial of service within the family. Knowledge of who is online and when. A family member who is also an approved peer can read family documents, as the design intends |

## Trust boundaries

```
 +-------------------------------- home LAN --------------------------------+
 |                                                                          |
 |  Device A (PWA)                          Server                          |
 |  +-------------------+   B1 TLS    +---------------+                     |
 |  | Svelte UI         |<----------->| Caddy (TLS)   |                     |
 |  | JS: WebRTC, Yjs,  |             +-------+-------+                     |
 |  | IndexedDB, local- |                     | plain HTTP, 127.0.0.1 (B2)  |
 |  | Storage           |             +-------v-------+                     |
 |  | wasm: Noise, vault|  B5 WebRTC  | tpt-cortex    |                     |
 |  | frames, Magic Link|<----------->| signaling only|                     |
 |  +---------+---------+  (direct,   | in-memory reg.|                     |
 |            |          Noise + DTLS) +---------------+                     |
 |            | B3 browser storage                                          |
 |            v (unprotected by the OS)                                     |
 |  Device B (PWA) ... same shape                                           |
 +--------------------------------------------------------------------------+

 B1  network to the browser: TLS terminated by Caddy (D2)
 B2  proxy to tpt-cortex: plain HTTP on loopback (must not be exposed, C1)
 B3  browser origin storage: no OS-level protection (D9, D10)
 B4  origin to other origins: CSP, no third-party scripts (D11)
 B5  peer to peer: DTLS, then Noise XX, then the approval gate
 B6  JavaScript to wasm: secrets are copied across and cannot be wiped in JS
 B7  operator to PWA code: the operator chooses the code every device loads
```

The hub is outside B5. It sees signals (SDP and ICE), not application data. The
approval gate sits inside B5 and decides whether a session forms at all.

## Controls and what they do

For each control: what it protects, what it does not, and the decisions and findings
it links to.

### Control 1. Family key and HMAC registration token (D6)

- **Does:** a device must prove knowledge of the family key to register with the hub.
  The token is `HMAC-SHA256(key, peer_id)`, compared in constant time
  (`crates/tpt-cortex/src/auth.rs`). The key itself is never sent.
- **Does not:** protect against replay. The token is static for each peer id
  (security review C2). It does not say which person or device is connecting. Anyone
  with the key can register as any peer id, and can take over an online one (C13). It
  does not protect the data path, which the approval gate covers.
- **Links:** D6; the hub's registration check; Attacks on A1.

### Control 2. TLS at the reverse proxy (D2)

- **Does:** keeps the token, signals, and the PWA's code off the LAN in cleartext, and
  gives the browser a secure context for the camera (D2, `deploy/Caddyfile.example`).
- **Does not:** protect anything if tpt-cortex is also reachable on its plain port. The
  default bind is `0.0.0.0:9911` (security review C1). It does not protect against a
  compromised Caddy or its root key (A11). It does not authenticate the peers.
- **Links:** D2; B1 and B2.

### Control 3. Noise XX between devices, with pinned static keys

- **Does:** mutual authentication of static keys, with a fresh ephemeral key per
  session. Confidentiality and integrity of every frame after the handshake
  (`crates/tpt-family-mesh-core/src/noise.rs`). A man in the middle that relays the
  handshake learns nothing and cannot form a session (tests `mitm_with_unpinned_key_is_rejected`,
  `fresh_sessions_use_fresh_ephemeral_keys`).
- **Does not:** tell you that a key belongs to the person you think. That is the
  approval gate's job. It is not bound to the DTLS session (security review N7). It
  does not protect a stolen private key (A2).
- **Links:** the approval gate; B5; D9 (the key that Noise uses).

### Control 4. The approval gate (per device key)

- **Does:** no session forms until a key is trusted. Until then the link waits in
  `awaiting-approval` and sends nothing except the handshake (`peerLink.ts`,
  `onHandshakeDone`; `noise.rs`, `Handshake::finish`). The approval prompt shows the full
  key, and warns when a name was used with a different key (`App.svelte`,
  `logic.ts:26-32`).
- **Does not:** protect against a person who approves the wrong key (R7). Approval has
  no expiry. A trusted key connects without a prompt on every later contact, anywhere
  it can reach a device that trusts it. Revocation is local to each device (N4).
- **Links:** the Noise gate; D9 (the approved keys are in IndexedDB); the trusted list (A3).

### Control 5. Device identity key in IndexedDB, unencrypted (D9)

- **Does:** lets the app connect without a passphrase at each launch. Clearing site data
  creates a new identity, which must then be approved again.
- **Does not:** protect against theft of the device or its browser profile (A2). A copy
  of the profile impersonates the device until revoked everywhere (R2).
- **Links:** D9. The residual risk is accepted in D9. The mitigation is revocation
  on every peer (control 4, N4). D9 also says family data at rest is encrypted in the
  vault. That is true for the vault only. Other documents are plaintext (S6), and D9's
  wording needs correcting.

### Control 6. Family key and peer name in localStorage (D10)

- **Does:** reconnects without typing the key again.
- **Does not:** protect the family key from anything that runs script on the origin
  (S4). Any script can read `tpt.familyKey`. With the key, it can register as any peer
  id. It does not give access to family data, because the approval gate still applies.
- **Links:** D10; D11 (the CSP is the control that keeps script out).

### Control 7. Content Security Policy (D11)

- **Does:** allows scripts, workers, and WebSocket connections only from the same origin,
  and allows wasm execution (`apps/hub/index.html:10-17`, and the header in
  `deploy/Caddyfile.example:27`). It blocks inline script, plugin content
  (`object-src 'none'`), and `<base>` injection (`base-uri 'none'`). `frame-ancestors 'none'`
  in the header stops framing.
- **Does not:** protect against a compromised server, which can serve any script (R1).
  `style-src 'unsafe-inline'` is allowed. Svelte needs it, and it weakens CSS injection
  defences. `frame-ancestors` is only in the header, not in the page's meta tag.
- **Links:** D11; D10 (localStorage is only as safe as the CSP).

### Control 8. Vault encryption (spec section 5; `crates/tpt-family-mesh-core/src/vault.rs`)

- **Does:** derives the key from the passphrase with Argon2id (m = 19 MiB, t = 2, p = 1),
  using a random 16-byte salt per vault. Seals each entry with XChaCha20-Poly1305 under
  a fresh random 24-byte nonce. Wrong keys and tampering return the same error. The key
  is zeroed on drop, and the PWA frees it on lock (`vault.ts:92-96`). The vault auto-locks
  after 5 minutes (`vault.ts:11`).
- **Does not:** protect against a weak passphrase. Any approved peer can test guesses
  offline, because the salt and a check blob are in the synced document (`vault.ts:70-82`,
  V1). The strength check is a heuristic (V2). The AEAD has no associated data, so entries
  can be swapped or rolled back by a peer with write access (V3). The passphrase cannot be
  wiped in JavaScript (V4). A lost passphrase means lost data (`docs/backup-and-recovery.md`,
  section 5).
- **Links:** spec section 5; the vault is the only encrypted data at rest (D9).

### Control 9. Passphrase strength check (UX guardrail)

- **Does:** warns about short, repeated, sequential, or common-word passphrases
  (`passphrase.rs`).
- **Does not:** estimate guessing resistance. A 16-character passphrase can pass as
  "Strong" with a few common words and a symbol (V2).
- **Links:** spec section 5.2 ("the UI enforces a passphrase strength check").

### Control 10. Input bounds on the hub and the mesh

- **Does:** limits text messages to 64 KiB, signal payloads to 32 KiB, peer ids to 64
  characters, the registration window to 10 seconds, and each connection to 50 messages
  a second. Frame decoding checks lengths and channel ids before it reads a payload. The
  Magic Link decoder limits the SDP and the decompressed size (`tpt-cortex/src/protocol.rs`,
  `server.rs`, `tpt-family-mesh-core/src/lib.rs`, `magic_link.rs`).
- **Does not:** limit the number of connections (C3). It does not stop a peer that is
  allowed to send 50 messages a second from keeping the link busy.
- **Links:** this is a hub control. It is not tied to D2, D6, D9, D10 or D11.

### Control 11. Path traversal guard for the PWA files (`static_files.rs`)

- **Does:** only serves normal path components under the static directory, and checks the
  canonical path against the canonical root. Percent-encoded dots are not decoded.
- **Does not:** protect against a local attacker who can change files in the directory.

### Control 12. Logging discipline

- **Does:** no token, key, SDP, or signal payload is logged by the server, and the PWA's
  six `console` calls log only identifiers and error objects (security review S1, S10).
- **Does not:** keep peer ids and device names out of the logs (security review S10). Peer
  ids are logged at info level.

### Control 13. Caddy security headers (D2, D11)

- **Does:** HSTS, `nosniff`, `Referrer-Policy: no-referrer` (keeps fragments and paths out
  of Referer), `Permissions-Policy` (camera only for this site), COOP, and the CSP header.
- **Does not:** protect against anything the operator changes in the Caddyfile.

### Control 14. Revocation (Settings, Trusted devices)

- **Does:** removes a key from the trust list on this device, and drops any live link
  with that key (`mesh.ts:413-423`, `views/Settings.svelte:59`).
- **Does not:** act on any other device. Each peer must revoke the key (N4). It does
  not change the family key, so a revoked device can still register with the hub, but
  the approval gate on each peer still blocks its data.

## Mapping of controls to decisions

| Decision | Subject | Controls that rely on it |
| --- | --- | --- |
| D2 | TLS by a reverse proxy | 2, 13. The hub's plaintext port must stay on loopback |
| D6 | Family key and HMAC token | 1. Replay (C2) and key strength (C9) are open items |
| D9 | Identity key in IndexedDB, unencrypted | 3, 4, 5. The accepted risk is theft of the profile. The statement that family data is encrypted at rest is incorrect outside the vault (S6) |
| D10 | Family key and peer name in localStorage | 6. Depends on the CSP and on the absence of third-party scripts |
| D11 | Content Security Policy | 7, 13. Protects D10 |
| Noise approval gate | Trust by key, decided by a person | 3, 4, 14 |

## Residual risks

| ID | Risk | Likelihood (family context) | Impact | Owner action |
| --- | --- | --- | --- | --- |
| R1 | The operator, or anyone who controls the server, serves altered PWA code. Every device that loads it is compromised | Low, if the operator is a trusted family member | Total: family key, identity, vault passphrase at entry | Operate the server yourself. Consider signed or pinned builds later |
| R2 | A stolen device, or a copy of its browser profile, keeps working until every peer revokes it | Medium | High | Revoke on every device. Rehearse the runbook (`docs/backup-and-recovery.md`, section 6) |
| R3 | Plaintext family documents at rest (chat, lists, calendar, album metadata) | Medium (any seized device) | Medium | Encrypt those documents, or correct D9 and say so in the install guide |
| R4 | Offline guessing of a weak vault passphrase by any approved peer or thief | Medium | High for the vault | Strong passphrase. Argon2 timing on a phone (todo Phase 7). Entropy-based check (V2) |
| R5 | The family key is shared and long-lived. Rotation is manual, and drops everyone offline until they re-enter it | Medium | Medium | Rotation runbook (`docs/backup-and-recovery.md`, section 4). Consider overlapping keys |
| R6 | Replay of a captured hub token (C2) | Low on TLS, High on plain HTTP (C1) | Impersonation of a peer id on the hub | Bind to loopback (C1). Challenge-response (C2) |
| R7 | A person approves a key that is not their family member's device | Low to medium, under pressure or in a hurry | High (the attacker gets family documents) | Compare the full key or at least 16 characters. Reject when unsure |
| R8 | Denial of service: many LAN connections (C3), takeover of an online peer id (C13), or a flood of handshakes | Low to medium | Availability | Connection caps. Rate limits on handshakes |
| R9 | Metadata: peer ids and online times in hub logs, device names, and mDNS announcements that reveal the computer name (C14) | High | Low to medium | Limit log retention. Choose neutral device names |
| R10 | Keys and plaintext in memory: the vault key while unlocked, and JavaScript copies of secrets that cannot be wiped (V4, N1) | Low (needs physical access while unlocked) | High while unlocked | Lock when leaving the device. Keep auto-lock short |
| R11 | Cryptographic design and code have not had an external review | Unknown | Unknown | External review before relying on vault data (todo Phase 11) |
| R12 | Dependency advisories: curve25519-dalek through snow (not reachable in the wasm build, per the dependency audit), smallstr through yrs (unmaintained) | Low | Low to medium | `docs/dependency-audit.md`. Track `snow` and `yrs` |
| R13 | The vault key never rotates on its own. A copy of the ciphertext stays decryptable by anyone who later learns the passphrase | Certain by design | High if the passphrase is later disclosed | Accepted by the spec. Change the passphrase after any disclosure (needs the change flow, open) |
| R14 | Peers with write access can roll back or swap vault entries, because the AEAD has no associated data (V3) | Low | Medium | Bind entry ids as associated data |
| R15 | No TURN relay: devices that cannot reach each other on the LAN cannot connect | Medium | Availability only | Decision D3. Run an external TURN if needed, and configure it in the PWA |
| R16 | Mobile browser behaviour (iOS, Android) is unverified. Camera scanning and install are not tested on devices | Certain until tested | Usability and possibly trust (for example, a service worker serving stale code) | Test on real phones (todo Phase 9) |

## What would change this model

- Challenge-response for the hub token (C2). It removes R6.
- Binding the hub to loopback by default (C1). It removes the plain-HTTP exposure.
- Encrypting non-vault documents at rest, or correcting D9 (S6). It changes R3.
- A revocation that propagates over the mesh, and a trusted-devices expiry. It changes R2.
- An entropy-based passphrase estimate and associated data in the vault. It changes R4 and R14.
- An external crypto review (todo Phase 11). It changes R11.
