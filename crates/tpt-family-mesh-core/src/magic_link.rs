// SPDX-License-Identifier: MIT OR Apache-2.0
//! P2P Magic Link encoding for SDP exchange (spec section 7.2).
//!
//! Link form: `<base>#join=<payload>`, where `<base>` is the tpt-cortex LAN
//! address (not a public host, per the local-only decision). The payload is
//!
//! ```text
//! base64url_nopad( deflate( kind_byte || sdp ) )
//! ```
//!
//! `kind_byte` is `o` for an offer and `a` for an answer. The decoder checks
//! the size of the input, the size after decompression (so a zip bomb cannot
//! blow up memory), and the SDP shape before it returns anything.

use std::io::{Read, Write};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;

/// Largest SDP accepted, in bytes. A typical offer with ICE candidates is a few KB.
pub const MAX_SDP_BYTES: usize = 16 * 1024;
/// Largest encoded payload accepted from a link.
pub const MAX_PAYLOAD_CHARS: usize = 16 * 1024;
const FRAGMENT_KEY: &str = "join=";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpKind {
    Offer,
    Answer,
}

impl SdpKind {
    fn byte(self) -> u8 {
        match self {
            SdpKind::Offer => b'o',
            SdpKind::Answer => b'a',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub kind: SdpKind,
    pub sdp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// Base address is not an http(s) URL without a fragment.
    BadBase,
    /// SDP is too large or not an SDP document.
    BadSdp,
    /// No `#join=` fragment in the link.
    NoFragment,
    /// Payload is too large.
    PayloadTooLarge,
    /// Payload is not valid base64url.
    BadBase64,
    /// Payload is not valid deflate data, or decompresses past the limit.
    BadCompression,
    /// Decoded bytes have an unknown kind byte.
    BadKind,
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            LinkError::BadBase => "base address must be an http(s) URL with no fragment",
            LinkError::BadSdp => "SDP is too large or malformed",
            LinkError::NoFragment => "link has no #join= fragment",
            LinkError::PayloadTooLarge => "link payload is too large",
            LinkError::BadBase64 => "link payload is not valid base64",
            LinkError::BadCompression => "link payload is not valid compressed data",
            LinkError::BadKind => "link payload has an unknown kind",
        };
        f.write_str(s)
    }
}

impl std::error::Error for LinkError {}

/// Check that an SDP document has the shape a WebRTC data channel needs.
pub fn validate_sdp(sdp: &str) -> Result<(), LinkError> {
    if sdp.len() > MAX_SDP_BYTES || sdp.is_empty() {
        return Err(LinkError::BadSdp);
    }
    if !sdp.starts_with("v=0") {
        return Err(LinkError::BadSdp);
    }
    // Only printable ASCII and line breaks. Rejects control bytes and non-ASCII.
    if !sdp
        .bytes()
        .all(|b| b == b'\r' || b == b'\n' || (0x20..0x7f).contains(&b))
    {
        return Err(LinkError::BadSdp);
    }
    // Every non-empty line must be `x=...` with a single letter key.
    for line in sdp.split(['\r', '\n']).filter(|l| !l.is_empty()) {
        let b = line.as_bytes();
        if b.len() < 2 || !b[0].is_ascii_lowercase() || b[1] != b'=' {
            return Err(LinkError::BadSdp);
        }
    }
    // A data channel needs an application media section.
    if !sdp.contains("m=application") {
        return Err(LinkError::BadSdp);
    }
    Ok(())
}

fn validate_base(base: &str) -> Result<(), LinkError> {
    let rest = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"));
    let ok = rest.is_some_and(|r| !r.is_empty())
        && !base.contains('#')
        && !base.contains(char::is_whitespace);
    if ok {
        Ok(())
    } else {
        Err(LinkError::BadBase)
    }
}

/// Build a Magic Link that carries an SDP offer or answer.
pub fn encode(base: &str, kind: SdpKind, sdp: &str) -> Result<String, LinkError> {
    validate_base(base)?;
    validate_sdp(sdp)?;
    let mut raw = Vec::with_capacity(sdp.len() + 1);
    raw.push(kind.byte());
    raw.extend_from_slice(sdp.as_bytes());

    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw).map_err(|_| LinkError::BadCompression)?;
    let compressed = enc.finish().map_err(|_| LinkError::BadCompression)?;
    Ok(format!(
        "{base}#{FRAGMENT_KEY}{}",
        URL_SAFE_NO_PAD.encode(compressed)
    ))
}

/// Read a Magic Link (or just its payload) and return the SDP it carries.
pub fn decode(link: &str) -> Result<Decoded, LinkError> {
    let (_, fragment) = link.split_once('#').ok_or(LinkError::NoFragment)?;
    let payload = fragment
        .strip_prefix(FRAGMENT_KEY)
        .ok_or(LinkError::NoFragment)?;
    decode_payload(payload)
}

/// Decode a bare payload, without the link prefix.
pub fn decode_payload(payload: &str) -> Result<Decoded, LinkError> {
    if payload.len() > MAX_PAYLOAD_CHARS {
        return Err(LinkError::PayloadTooLarge);
    }
    let compressed = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| LinkError::BadBase64)?;

    // Read at most one byte past the limit, so an oversized stream is caught
    // without holding all of it in memory.
    let limit = (MAX_SDP_BYTES + 1) as u64;
    let mut raw = Vec::new();
    DeflateDecoder::new(&compressed[..])
        .take(limit)
        .read_to_end(&mut raw)
        .map_err(|_| LinkError::BadCompression)?;
    if raw.len() as u64 >= limit {
        return Err(LinkError::BadCompression);
    }

    let (&kind_byte, body) = raw.split_first().ok_or(LinkError::BadKind)?;
    let kind = match kind_byte {
        b'o' => SdpKind::Offer,
        b'a' => SdpKind::Answer,
        _ => return Err(LinkError::BadKind),
    };
    let sdp = String::from_utf8(body.to_vec()).map_err(|_| LinkError::BadSdp)?;
    validate_sdp(&sdp)?;
    Ok(Decoded { kind, sdp })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://192.168.1.20:9911";

    fn sdp() -> String {
        [
            "v=0",
            "o=- 4611731400430051336 2 IN IP4 127.0.0.1",
            "s=-",
            "t=0 0",
            "a=group:BUNDLE 0",
            "m=application 9 UDP/DTLS/SCTP webrtc-datachannel",
            "c=IN IP4 0.0.0.0",
            "a=ice-ufrag:abcd",
            "a=ice-pwd:0123456789abcdef0123456",
            "a=fingerprint:sha-256 AA:BB:CC",
            "a=sctp-port:5000",
            "",
        ]
        .join("\r\n")
    }

    #[test]
    fn offer_round_trips_through_a_link() {
        let link = encode(BASE, SdpKind::Offer, &sdp()).unwrap();
        assert!(link.starts_with("https://192.168.1.20:9911#join="));
        let d = decode(&link).unwrap();
        assert_eq!(d.kind, SdpKind::Offer);
        assert_eq!(d.sdp, sdp());
    }

    #[test]
    fn answer_kind_is_preserved() {
        let link = encode(BASE, SdpKind::Answer, &sdp()).unwrap();
        assert_eq!(decode(&link).unwrap().kind, SdpKind::Answer);
    }

    #[test]
    fn payload_is_url_safe() {
        let link = encode(BASE, SdpKind::Offer, &sdp()).unwrap();
        let payload = link.split_once("join=").unwrap().1;
        assert!(payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }

    #[test]
    fn bad_base_addresses_are_rejected() {
        for base in [

            "https://",
            "https://a#b",
            "https://a b",
        ] {
            assert_eq!(
                encode(base, SdpKind::Offer, &sdp()),
                Err(LinkError::BadBase),
                "{base}"
            );
        }
    }

    #[test]
    fn malformed_sdp_is_rejected() {
        assert_eq!(validate_sdp(""), Err(LinkError::BadSdp));
        assert_eq!(validate_sdp("hello"), Err(LinkError::BadSdp));
        assert_eq!(
            validate_sdp("v=0\r\nno-equals-here"),
            Err(LinkError::BadSdp)
        );
        assert_eq!(
            validate_sdp("v=0\r\ns=-\r\n"),
            Err(LinkError::BadSdp),
            "no m=application"
        );
        let with_control = sdp().replace("s=-", "s=\u{7}-");
        assert_eq!(validate_sdp(&with_control), Err(LinkError::BadSdp));
    }

    #[test]
    fn oversized_sdp_is_rejected() {
        let big = format!("{}a=x:{}\r\n", sdp(), "y".repeat(MAX_SDP_BYTES));
        assert_eq!(validate_sdp(&big), Err(LinkError::BadSdp));
    }

    #[test]
    fn link_without_fragment_is_rejected() {
        assert_eq!(decode("https://x.local/"), Err(LinkError::NoFragment));
        assert_eq!(
            decode("https://x.local/#other=1"),
            Err(LinkError::NoFragment)
        );
    }

    #[test]
    fn invalid_base64_is_rejected() {
        assert_eq!(
            decode_payload("!!!not base64!!!"),
            Err(LinkError::BadBase64)
        );
    }

    #[test]
    fn invalid_deflate_is_rejected() {
        let junk = URL_SAFE_NO_PAD.encode([0xFFu8; 32]);
        assert_eq!(decode_payload(&junk), Err(LinkError::BadCompression));
    }

    #[test]
    fn decompression_bomb_is_rejected() {
        // A valid SDP prefix followed by far more than the limit of zeros.
        let mut raw = vec![b'o'];
        raw.extend_from_slice(sdp().as_bytes());
        raw.extend(std::iter::repeat(b' ').take(4 * MAX_SDP_BYTES));
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&raw).unwrap();
        let payload = URL_SAFE_NO_PAD.encode(enc.finish().unwrap());
        assert!(
            payload.len() < MAX_PAYLOAD_CHARS,
            "test payload should compress small"
        );
        assert_eq!(decode_payload(&payload), Err(LinkError::BadCompression));
    }

    #[test]
    fn oversized_payload_is_rejected_before_decoding() {
        let huge = "A".repeat(MAX_PAYLOAD_CHARS + 1);
        assert_eq!(decode_payload(&huge), Err(LinkError::PayloadTooLarge));
    }

    #[test]
    fn unknown_kind_byte_is_rejected() {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
        let mut raw = vec![b'x'];
        raw.extend_from_slice(sdp().as_bytes());
        enc.write_all(&raw).unwrap();
        let payload = URL_SAFE_NO_PAD.encode(enc.finish().unwrap());
        assert_eq!(decode_payload(&payload), Err(LinkError::BadKind));
    }
}
