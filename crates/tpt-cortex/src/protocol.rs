// SPDX-License-Identifier: MIT OR Apache-2.0
//! Hub Mode signaling messages (spec section 7.1). JSON over WebSocket.
//!
//! Server to client, first of all:
//! - `{"type":"challenge","nonce":"<64 lowercase hex>"}` (sent before anything is read)
//!
//! Client to server:
//! - `{"type":"register","peer_id":"alice","token":"<hex>"}` (must be first; see auth.rs)
//! - `{"type":"signal","to":"bob","payload":{...}}` (SDP or ICE, opaque to the server)
//!
//! Server to client, after the challenge:
//! - `{"type":"registered","peer_id":"alice","peers":["bob"]}`
//! - `{"type":"peers","peers":["alice","bob"]}` (sent whenever the list changes)
//! - `{"type":"signal","from":"alice","payload":{...}}` (the server sets `from`)
//! - `{"type":"error","message":"..."}`

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Largest text message accepted from a client.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
/// Largest serialized signal payload (SDP plus ICE fits well inside this).
pub const MAX_SIGNAL_PAYLOAD_BYTES: usize = 32 * 1024;
pub const MAX_PEER_ID_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Register { peer_id: String, token: String },
    Signal { to: String, payload: Value },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Challenge { nonce: String },
    Registered { peer_id: String, peers: Vec<String> },
    Peers { peers: Vec<String> },
    Signal { from: String, payload: Value },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    TooLarge,
    Malformed,
    BadPeerId,
    PayloadTooLarge,
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            ProtocolError::TooLarge => "message too large",
            ProtocolError::Malformed => "malformed message",
            ProtocolError::BadPeerId => "peer id must be 1-64 characters of a-z, A-Z, 0-9, _ or -",
            ProtocolError::PayloadTooLarge => "signal payload too large",
        };
        f.write_str(s)
    }
}

impl std::error::Error for ProtocolError {}

/// Peer ids are short and limited to safe characters. They appear in logs and
/// in the peer list the other devices show.
pub fn validate_peer_id(id: &str) -> Result<(), ProtocolError> {
    let ok = !id.is_empty()
        && id.len() <= MAX_PEER_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(ProtocolError::BadPeerId)
    }
}

/// Parse and bound-check one client text frame.
pub fn parse_client(text: &str) -> Result<ClientMsg, ProtocolError> {
    if text.len() > MAX_MESSAGE_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    let msg: ClientMsg = serde_json::from_str(text).map_err(|_| ProtocolError::Malformed)?;
    match &msg {
        ClientMsg::Register { peer_id, .. } => validate_peer_id(peer_id)?,
        ClientMsg::Signal { to, payload } => {
            validate_peer_id(to)?;
            let size = serde_json::to_string(payload)
                .map_err(|_| ProtocolError::Malformed)?
                .len();
            if size > MAX_SIGNAL_PAYLOAD_BYTES {
                return Err(ProtocolError::PayloadTooLarge);
            }
        }
    }
    Ok(msg)
}

pub fn encode_server(msg: &ServerMsg) -> String {
    // Serializing these plain structs cannot fail.
    serde_json::to_string(msg)
        .unwrap_or_else(|_| "{\"type\":\"error\",\"message\":\"internal\"}".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_register() {
        let m = parse_client(r#"{"type":"register","peer_id":"alice","token":"ab"}"#).unwrap();
        assert_eq!(
            m,
            ClientMsg::Register {
                peer_id: "alice".into(),
                token: "ab".into()
            }
        );
    }

    #[test]
    fn parses_signal_with_opaque_payload() {
        let text = r#"{"type":"signal","to":"bob","payload":{"sdp":"v=0","x":[1,2]}}"#;
        match parse_client(text).unwrap() {
            ClientMsg::Signal { to, payload } => {
                assert_eq!(to, "bob");
                assert_eq!(payload, json!({"sdp":"v=0","x":[1,2]}));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn rejects_bad_json_and_unknown_types() {
        assert_eq!(parse_client("not json"), Err(ProtocolError::Malformed));
        assert_eq!(
            parse_client(r#"{"type":"nope"}"#),
            Err(ProtocolError::Malformed)
        );
    }

    #[test]
    fn rejects_oversized_messages() {
        let big = format!(
            r#"{{"type":"signal","to":"bob","payload":"{}"}}"#,
            "x".repeat(MAX_MESSAGE_BYTES)
        );
        assert_eq!(parse_client(&big), Err(ProtocolError::TooLarge));
    }

    #[test]
    fn rejects_oversized_signal_payload() {
        let big = format!(
            r#"{{"type":"signal","to":"bob","payload":"{}"}}"#,
            "x".repeat(MAX_SIGNAL_PAYLOAD_BYTES)
        );
        assert_eq!(parse_client(&big), Err(ProtocolError::PayloadTooLarge));
    }

    #[test]
    fn peer_id_rules() {
        assert!(validate_peer_id("alice_01-phone").is_ok());
        assert_eq!(validate_peer_id(""), Err(ProtocolError::BadPeerId));
        assert_eq!(validate_peer_id("a b"), Err(ProtocolError::BadPeerId));
        assert_eq!(validate_peer_id("a/b"), Err(ProtocolError::BadPeerId));
        assert_eq!(
            validate_peer_id(&"x".repeat(65)),
            Err(ProtocolError::BadPeerId)
        );
        assert_eq!(validate_peer_id("<script>"), Err(ProtocolError::BadPeerId));
    }

    #[test]
    fn server_messages_encode_with_type_tags() {
        let s = encode_server(&ServerMsg::Signal {
            from: "alice".into(),
            payload: json!({"k":1}),
        });
        assert_eq!(s, r#"{"type":"signal","from":"alice","payload":{"k":1}}"#);
    }
}
