// SPDX-License-Identifier: MIT OR Apache-2.0
//! wasm-bindgen surface over `tpt-family-mesh-core`, used by the PWA.
//!
//! No webrtc-rs here. The browser transport uses the native RTCPeerConnection
//! through web-sys or the JS API (Phase 3). This crate supplies framing,
//! Noise XX peer authentication, vault crypto, and the Magic Link codec.
//!
//! Secrets stay in wasm memory. The vault key and the Noise static private key
//! are never returned as objects that JavaScript can copy, except the identity
//! private key, which the PWA must persist (see docs/decisions.md D9).

use tpt_family_mesh_core as core;
use wasm_bindgen::prelude::*;

// ---------- framing ----------

/// A decoded frame, owning its payload, for JavaScript callers.
#[wasm_bindgen]
pub struct DecodedFrame {
    channel_id: u8,
    sequence: u32,
    payload: Vec<u8>,
}

#[wasm_bindgen]
impl DecodedFrame {
    #[wasm_bindgen(getter, js_name = channelId)]
    pub fn channel_id(&self) -> u8 {
        self.channel_id
    }

    #[wasm_bindgen(getter)]
    pub fn sequence(&self) -> u32 {
        self.sequence
    }

    #[wasm_bindgen(getter)]
    pub fn payload(&self) -> Vec<u8> {
        self.payload.clone()
    }
}

/// Encode one frame for the wire.
#[wasm_bindgen(js_name = encodeFrame)]
pub fn encode_frame(channel_id: u8, sequence: u32, payload: &[u8]) -> Result<Vec<u8>, JsError> {
    core::encode(channel_id, sequence, payload).map_err(js_err)
}

/// Decode and validate one frame received from the wire.
#[wasm_bindgen(js_name = decodeFrame)]
pub fn decode_frame(bytes: &[u8]) -> Result<DecodedFrame, JsError> {
    let frame = core::decode(bytes).map_err(js_err)?;
    Ok(DecodedFrame {
        channel_id: frame.channel_id,
        sequence: frame.sequence,
        payload: frame.payload.to_vec(),
    })
}

/// Name of the app that owns a channel id, for routing in the PWA.
#[wasm_bindgen(js_name = channelApp)]
pub fn channel_app(channel_id: u8) -> Result<String, JsError> {
    core::route(channel_id)
        .map(|spec| spec.app.to_string())
        .map_err(js_err)
}

/// Maximum payload size in bytes.
#[wasm_bindgen(js_name = maxPayload)]
pub fn max_payload() -> usize {
    core::MAX_PAYLOAD
}

// ---------- Noise XX peer authentication ----------

/// This device's long-term static identity.
#[wasm_bindgen]
pub struct Identity {
    inner: core::noise::Identity,
}

#[wasm_bindgen]
impl Identity {
    /// Generate a new identity.
    #[wasm_bindgen(constructor)]
    pub fn generate() -> Result<Identity, JsError> {
        Ok(Identity {
            inner: core::noise::Identity::generate().map_err(js_err)?,
        })
    }

    /// Restore an identity from stored keys.
    #[wasm_bindgen(js_name = fromParts)]
    pub fn from_parts(public: Vec<u8>, private: Vec<u8>) -> Identity {
        Identity {
            inner: core::noise::Identity::from_parts(public, private),
        }
    }

    #[wasm_bindgen(getter, js_name = publicKey)]
    pub fn public_key(&self) -> Vec<u8> {
        self.inner.public.clone()
    }

    /// The private key, for IndexedDB. Keep it out of logs and URLs.
    #[wasm_bindgen(getter, js_name = privateKey)]
    pub fn private_key(&self) -> Vec<u8> {
        self.inner.private_key().to_vec()
    }
}

/// The set of approved peer static keys.
#[wasm_bindgen]
pub struct Trust {
    inner: core::noise::PeerTrust,
}

#[wasm_bindgen]
impl Trust {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Trust {
        Trust {
            inner: core::noise::PeerTrust::new(),
        }
    }

    pub fn pin(&mut self, public: &[u8]) {
        self.inner.pin(public);
    }

    pub fn revoke(&mut self, public: &[u8]) {
        self.inner.revoke(public);
    }

    #[wasm_bindgen(js_name = isTrusted)]
    pub fn is_trusted(&self, public: &[u8]) -> bool {
        self.inner.is_trusted(public)
    }
}

impl Default for Trust {
    fn default() -> Self {
        Self::new()
    }
}

/// One side of a Noise XX handshake. The PWA exchanges the three messages
/// over the data channel before any app traffic.
#[wasm_bindgen]
pub struct Handshake {
    inner: Option<core::noise::Handshake>,
}

#[wasm_bindgen]
impl Handshake {
    /// Start as the side that sends first (message 1).
    pub fn initiator(identity: &Identity) -> Result<Handshake, JsError> {
        Ok(Handshake {
            inner: Some(core::noise::Handshake::initiator(&identity.inner).map_err(js_err)?),
        })
    }

    pub fn responder(identity: &Identity) -> Result<Handshake, JsError> {
        Ok(Handshake {
            inner: Some(core::noise::Handshake::responder(&identity.inner).map_err(js_err)?),
        })
    }

    /// The next outgoing handshake message.
    pub fn write(&mut self) -> Result<Vec<u8>, JsError> {
        self.state()?.write().map_err(js_err)
    }

    /// Consume the next incoming handshake message.
    pub fn read(&mut self, message: &[u8]) -> Result<(), JsError> {
        self.state()?.read(message).map_err(js_err)
    }

    #[wasm_bindgen(js_name = isFinished)]
    pub fn is_finished(&self) -> bool {
        self.inner.as_ref().is_some_and(|h| h.is_finished())
    }

    /// The remote static key, once the handshake has produced it.
    #[wasm_bindgen(js_name = remotePublic)]
    pub fn remote_public(&self) -> Option<Vec<u8>> {
        self.inner.as_ref().and_then(|h| h.remote_public())
    }

    /// Finish the handshake. Fails if the remote key is not trusted.
    pub fn finish(&mut self, trust: &Trust) -> Result<Session, JsError> {
        let hs = self
            .inner
            .take()
            .ok_or_else(|| JsError::new("handshake already finished"))?;
        let session = hs.finish(&trust.inner).map_err(js_err)?;
        Ok(Session { inner: session })
    }

    fn state(&mut self) -> Result<&mut core::noise::Handshake, JsError> {
        self.inner
            .as_mut()
            .ok_or_else(|| JsError::new("handshake already finished"))
    }
}

/// An encrypted channel to one authenticated peer.
#[wasm_bindgen]
pub struct Session {
    inner: core::noise::Session,
}

#[wasm_bindgen]
impl Session {
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.seal(plaintext).map_err(js_err)
    }

    pub fn open(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.open(ciphertext).map_err(js_err)
    }

    #[wasm_bindgen(js_name = remotePublic)]
    pub fn remote_public(&self) -> Vec<u8> {
        self.inner.remote_public().to_vec()
    }
}

// ---------- vault crypto ----------

/// A fresh 16-byte salt for a new vault.
#[wasm_bindgen(js_name = vaultNewSalt)]
pub fn vault_new_salt() -> Result<Vec<u8>, JsError> {
    core::vault::new_salt().map(|s| s.to_vec()).map_err(js_err)
}

/// A vault key. It lives only in wasm memory and is zeroed when freed.
#[wasm_bindgen]
pub struct VaultKey {
    inner: core::vault::VaultKey,
}

#[wasm_bindgen]
impl VaultKey {
    /// Derive the key from the passphrase and the vault's stored salt.
    #[wasm_bindgen(js_name = derive)]
    pub fn derive(passphrase: &str, salt: &[u8]) -> Result<VaultKey, JsError> {
        let salt: [u8; core::vault::SALT_LEN] = salt
            .try_into()
            .map_err(|_| JsError::new("salt must be 16 bytes"))?;
        Ok(VaultKey {
            inner: core::vault::derive_key(passphrase.as_bytes(), &salt).map_err(js_err)?,
        })
    }

    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, JsError> {
        core::vault::seal(&self.inner, plaintext).map_err(js_err)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, JsError> {
        core::vault::open(&self.inner, sealed).map_err(js_err)
    }

    /// Seal with associated data. Opening requires the same `aad`.
    #[wasm_bindgen(js_name = sealAad)]
    pub fn seal_aad(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.seal_with_aad(plaintext, aad).map_err(js_err)
    }

    /// Open a message sealed with `sealAad`. Fails if `aad` differs.
    #[wasm_bindgen(js_name = openAad)]
    pub fn open_aad(&self, sealed: &[u8], aad: &[u8]) -> Result<Vec<u8>, JsError> {
        self.inner.open_with_aad(sealed, aad).map_err(js_err)
    }
}

/// Result of the passphrase check.
#[wasm_bindgen]
pub struct StrengthReport {
    strength: String,
    warnings: Vec<String>,
}

#[wasm_bindgen]
impl StrengthReport {
    /// "weak", "fair", or "strong".
    #[wasm_bindgen(getter)]
    pub fn strength(&self) -> String {
        self.strength.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }
}

#[wasm_bindgen(js_name = checkPassphrase)]
pub fn check_passphrase(passphrase: &str) -> StrengthReport {
    let report = core::passphrase::check(passphrase);
    StrengthReport {
        strength: match report.strength {
            core::passphrase::Strength::Weak => "weak",
            core::passphrase::Strength::Fair => "fair",
            core::passphrase::Strength::Strong => "strong",
        }
        .to_string(),
        warnings: report.warnings.iter().map(|w| w.to_string()).collect(),
    }
}

// ---------- Magic Link ----------

/// A decoded Magic Link: its kind ("offer" or "answer") and the SDP.
#[wasm_bindgen]
pub struct MagicLinkPayload {
    kind: String,
    sdp: String,
}

#[wasm_bindgen]
impl MagicLinkPayload {
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn sdp(&self) -> String {
        self.sdp.clone()
    }
}

/// Build `<base>#join=<payload>` from an SDP. `kind` is "offer" or "answer".
#[wasm_bindgen(js_name = magicLinkEncode)]
pub fn magic_link_encode(base: &str, kind: &str, sdp: &str) -> Result<String, JsError> {
    let kind = match kind {
        "offer" => core::magic_link::SdpKind::Offer,
        "answer" => core::magic_link::SdpKind::Answer,
        _ => return Err(JsError::new("kind must be \"offer\" or \"answer\"")),
    };
    core::magic_link::encode(base, kind, sdp).map_err(js_err)
}

/// Read a Magic Link, or just its payload. Validates the SDP before returning.
#[wasm_bindgen(js_name = magicLinkDecode)]
pub fn magic_link_decode(link: &str) -> Result<MagicLinkPayload, JsError> {
    let decoded = core::magic_link::decode(link).map_err(js_err)?;
    Ok(MagicLinkPayload {
        kind: match decoded.kind {
            core::magic_link::SdpKind::Offer => "offer",
            core::magic_link::SdpKind::Answer => "answer",
        }
        .to_string(),
        sdp: decoded.sdp,
    })
}

// ---------- channel-0 presence ----------

/// Encode a heartbeat (tag 3, u32 sequence). Send it on channel 0.
#[wasm_bindgen(js_name = encodeHeartbeat)]
pub fn encode_heartbeat(sequence: u32) -> Vec<u8> {
    core::presence::encode_heartbeat(sequence)
}

/// Decode a heartbeat and return its sequence. Throws for any other message,
/// so the caller can ignore channel-0 messages it does not own.
#[wasm_bindgen(js_name = decodeHeartbeat)]
pub fn decode_heartbeat(bytes: &[u8]) -> Result<u32, JsError> {
    core::presence::decode_heartbeat(bytes).map_err(js_err)
}

/// Per-peer online/offline tracking. Time is passed in as milliseconds from
/// the caller (`Date.now()`), so the core never reads a clock.
#[wasm_bindgen]
pub struct PresenceTracker {
    inner: core::presence::PresenceTracker,
}

#[wasm_bindgen]
impl PresenceTracker {
    /// `timeoutMs` defaults to 15000.
    #[wasm_bindgen(constructor)]
    pub fn new(timeout_ms: Option<f64>) -> PresenceTracker {
        let timeout = timeout_ms.map_or(core::presence::DEFAULT_TIMEOUT_MS, to_ms);
        PresenceTracker {
            inner: core::presence::PresenceTracker::new(timeout),
        }
    }

    /// Record a heartbeat. Returns true if this peer just came online.
    #[wasm_bindgen(js_name = onHeartbeat)]
    pub fn on_heartbeat(&mut self, peer: &str, sequence: u32, now_ms: f64) -> bool {
        self.inner
            .on_heartbeat(peer, sequence, to_ms(now_ms))
            .is_some()
    }

    /// Advance the clock. Returns the peers that just went offline.
    pub fn poll(&mut self, now_ms: f64) -> Vec<String> {
        self.inner
            .poll(to_ms(now_ms))
            .into_iter()
            .filter_map(|event| match event {
                core::presence::PresenceEvent::Offline(peer) => Some(peer),
                core::presence::PresenceEvent::Online(_) => None,
            })
            .collect()
    }

    #[wasm_bindgen(js_name = isOnline)]
    pub fn is_online(&self, peer: &str) -> bool {
        self.inner.is_online(peer)
    }

    #[wasm_bindgen(js_name = onlinePeers)]
    pub fn online_peers(&self) -> Vec<String> {
        self.inner.online_peers()
    }

    /// Forget a peer. Returns true if it was known.
    pub fn remove(&mut self, peer: &str) -> bool {
        self.inner.remove(peer)
    }
}

// ---------- scheduler and blobs ----------

/// Weighted fair queue over encoded frames (spec section 4.2).
#[wasm_bindgen]
pub struct Scheduler {
    inner: core::Scheduler,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl Scheduler {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Scheduler {
        Scheduler {
            inner: core::Scheduler::new(),
        }
    }

    /// Queue one encoded frame. Throws for a channel id outside 0-15.
    pub fn enqueue(&mut self, channel_id: u8, frame: &[u8]) -> Result<(), JsError> {
        self.inner
            .enqueue(channel_id, frame.to_vec())
            .map_err(js_err)
    }

    /// The next frame to send as `{ channelId, frame }`, where `frame` is a
    /// Uint8Array of the encoded frame. Returns undefined when all queues are empty.
    #[wasm_bindgen(js_name = nextFrame)]
    pub fn next_frame(&mut self) -> JsValue {
        match self.inner.next_frame() {
            None => JsValue::UNDEFINED,
            Some((channel_id, frame)) => {
                let obj = js_sys::Object::new();
                set_prop(&obj, "channelId", &JsValue::from(channel_id));
                set_prop(&obj, "frame", &js_sys::Uint8Array::from(frame.as_slice()));
                obj.into()
            }
        }
    }

    #[wasm_bindgen(js_name = isEmpty)]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn pending(&self, channel_id: u8) -> usize {
        self.inner.pending(channel_id)
    }
}

/// Splits a blob into chunk payloads for channels 6-15.
#[wasm_bindgen]
pub struct BlobSender {
    chunks: Vec<Vec<u8>>,
}

#[wasm_bindgen]
impl BlobSender {
    /// `blobId` must be 16 bytes. Chunks are built up front.
    #[wasm_bindgen(constructor)]
    pub fn new(blob_id: &[u8], data: &[u8]) -> Result<BlobSender, JsError> {
        let id = blob_id_arg(blob_id)?;
        Ok(BlobSender {
            chunks: core::blob::chunk_blob(id, data).map_err(js_err)?,
        })
    }

    #[wasm_bindgen(js_name = chunkCount)]
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// The encoded chunk payload at `index`. Put it in a frame on channel 6-15.
    pub fn chunk(&self, index: u32) -> Result<Vec<u8>, JsError> {
        self.chunks
            .get(index as usize)
            .cloned()
            .ok_or_else(|| JsError::new("chunk index out of range"))
    }
}

/// Reassembles blobs received on channels 6-15. Transfers that go quiet for
/// `timeoutMs` are dropped by `sweep`.
#[wasm_bindgen]
pub struct BlobReceiver {
    table: core::transfer::BlobTable,
}

#[wasm_bindgen]
impl BlobReceiver {
    #[wasm_bindgen(constructor)]
    pub fn new(timeout_ms: f64) -> BlobReceiver {
        BlobReceiver {
            table: core::transfer::BlobTable::new(to_ms(timeout_ms)),
        }
    }

    /// Accept one chunk payload. Returns "duplicate" if the chunk was already
    /// held, "complete" if this chunk finished the blob, else "partial".
    #[wasm_bindgen(js_name = acceptPayload)]
    pub fn accept_payload(&mut self, payload: &[u8], now_ms: f64) -> Result<String, JsError> {
        let blob_id = core::blob::parse_chunk(payload).map_err(js_err)?.blob_id;
        let accepted = self
            .table
            .accept_payload(payload, to_ms(now_ms))
            .map_err(js_err)?;
        Ok(match accepted {
            core::blob::Accepted::Duplicate => "duplicate",
            core::blob::Accepted::New => {
                if self.table.get(&blob_id).is_some_and(|rx| rx.is_complete()) {
                    "complete"
                } else {
                    "partial"
                }
            }
        }
        .to_string())
    }

    /// Verify the SHA-256 and return the blob. Throws if chunks are missing or
    /// the hash differs. On success the transfer is released.
    pub fn finish(&mut self, blob_id: &[u8], expected_sha256: &[u8]) -> Result<Vec<u8>, JsError> {
        let id = blob_id_arg(blob_id)?;
        let hash: [u8; 32] = expected_sha256
            .try_into()
            .map_err(|_| JsError::new("sha256 must be 32 bytes"))?;
        let data = self
            .table
            .get(&id)
            .ok_or_else(|| JsError::new("unknown blob"))?
            .finish(&hash)
            .map_err(js_err)?;
        self.table.take(&id);
        Ok(data)
    }

    /// True once every chunk of the blob is held. False if the blob is unknown.
    #[wasm_bindgen(js_name = isComplete)]
    pub fn is_complete(&self, blob_id: &[u8]) -> Result<bool, JsError> {
        let id = blob_id_arg(blob_id)?;
        Ok(self.table.get(&id).is_some_and(|rx| rx.is_complete()))
    }

    /// Chunk indices still missing for a blob. Empty if the blob is unknown.
    #[wasm_bindgen(js_name = missingFor)]
    pub fn missing_for(&self, blob_id: &[u8]) -> Result<Vec<u32>, JsError> {
        let id = blob_id_arg(blob_id)?;
        Ok(self.table.get(&id).map_or_else(Vec::new, |rx| rx.missing()))
    }

    /// Drop stale transfers. Returns how many were removed.
    pub fn sweep(&mut self, now_ms: f64) -> usize {
        self.table.sweep(to_ms(now_ms))
    }
}

/// Encode a retransmit request for the missing chunk indices of one blob.
#[wasm_bindgen(js_name = encodeRetransmit)]
pub fn encode_retransmit(blob_id: &[u8], missing: &[u32]) -> Result<Vec<u8>, JsError> {
    core::transfer::RetransmitRequest {
        blob_id: blob_id_arg(blob_id)?,
        missing: missing.to_vec(),
    }
    .encode()
    .map_err(js_err)
}

/// Decode a retransmit request into `{ blobId: Uint8Array(16), missing: Uint32Array }`.
/// Throws on bad lengths.
#[wasm_bindgen(js_name = decodeRetransmit)]
pub fn decode_retransmit(bytes: &[u8]) -> Result<JsValue, JsError> {
    let req = core::transfer::RetransmitRequest::decode(bytes).map_err(js_err)?;
    let obj = js_sys::Object::new();
    set_prop(&obj, "blobId", &js_sys::Uint8Array::from(&req.blob_id[..]));
    set_prop(
        &obj,
        "missing",
        &js_sys::Uint32Array::from(req.missing.as_slice()),
    );
    Ok(obj.into())
}

fn set_prop(obj: &js_sys::Object, key: &str, value: &JsValue) {
    // Setting a plain data property on a fresh object cannot fail.
    let _ = js_sys::Reflect::set(obj, &JsValue::from_str(key), value);
}

fn blob_id_arg(bytes: &[u8]) -> Result<[u8; core::blob::BLOB_ID_LEN], JsError> {
    bytes
        .try_into()
        .map_err(|_| JsError::new("blob id must be 16 bytes"))
}

/// JavaScript numbers carry milliseconds. Negative and NaN values become 0.
fn to_ms(value: f64) -> u64 {
    value as u64
}

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}
