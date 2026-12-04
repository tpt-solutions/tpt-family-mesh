// SPDX-License-Identifier: MIT OR Apache-2.0
//! wasm-bindgen surface over `tpt-family-mesh-core`.
//!
//! No webrtc-rs here. The browser transport uses the native RTCPeerConnection
//! through web-sys (Phase 3).

use tpt_family_mesh_core as core;
use wasm_bindgen::prelude::*;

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
    core::encode(channel_id, sequence, payload).map_err(|e| JsError::new(&e.to_string()))
}

/// Decode and validate one frame received from the wire.
#[wasm_bindgen(js_name = decodeFrame)]
pub fn decode_frame(bytes: &[u8]) -> Result<DecodedFrame, JsError> {
    let frame = core::decode(bytes).map_err(|e| JsError::new(&e.to_string()))?;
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
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Maximum payload size in bytes.
#[wasm_bindgen(js_name = maxPayload)]
pub fn max_payload() -> usize {
    core::MAX_PAYLOAD
}
