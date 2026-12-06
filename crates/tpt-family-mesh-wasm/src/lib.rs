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

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}
