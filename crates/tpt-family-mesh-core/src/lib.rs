// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure Rust framing, channel map and demultiplexer for tpt-family-mesh.
//!
//! Wire format of one frame (one frame per data-channel message), all
//! multi-byte integers big-endian:
//!
//! ```text
//! +-------------+---------------+----------------+-----------------------+
//! | channel_id  | sequence      | payload_length | payload               |
//! | u8          | u32           | u16            | [u8; payload_length]  |
//! +-------------+---------------+----------------+-----------------------+
//! ```
//!
//! Routing uses only the header. The payload is never parsed by the demuxer.

use std::fmt;

pub mod blob;
pub mod magic_link;
pub mod noise;
pub mod ordering;
pub mod passphrase;
pub mod presence;
pub mod scheduler;
pub mod sync;
pub mod transfer;
pub mod vault;

pub use ordering::{Delivered, Receiver, RecvError, Sequencer};
pub use scheduler::Scheduler;

/// Size of the fixed header: 1 (channel) + 4 (sequence) + 2 (length).
pub const HEADER_LEN: usize = 7;

/// Largest payload a frame may carry: 60 KiB. Larger frames are rejected on
/// both encode and decode. This is below the u16 limit of `payload_length`.
pub const MAX_PAYLOAD: usize = 60 * 1024;

/// Number of logical channels. Valid channel ids are `0..CHANNEL_COUNT`.
pub const CHANNEL_COUNT: u8 = 16;

/// Scheduling priority tier of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Critical,
    High,
    Medium,
    Low,
}

/// Static description of one logical channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSpec {
    pub id: u8,
    pub app: &'static str,
    pub priority: Priority,
    pub reliable: bool,
    pub ordered: bool,
}

/// The channel map from spec section 3.1.
///
/// Channel 0 carries heartbeats and presence, which are unreliable and
/// unordered. The Yjs state-vector exchange (added in spec section 3.1) also
/// uses channel 0. Those messages must be sent reliably, so the sender marks
/// them per message. The channel spec only describes the default.
pub const CHANNELS: [ChannelSpec; CHANNEL_COUNT as usize] = [
    ChannelSpec {
        id: 0,
        app: "system",
        priority: Priority::Critical,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 1,
        app: "tpt-chat",
        priority: Priority::High,
        reliable: true,
        ordered: true,
    },
    ChannelSpec {
        id: 2,
        app: "tpt-vault",
        priority: Priority::High,
        reliable: true,
        ordered: true,
    },
    ChannelSpec {
        id: 3,
        app: "tpt-lists",
        priority: Priority::Medium,
        reliable: true,
        ordered: true,
    },
    ChannelSpec {
        id: 4,
        app: "tpt-calendar",
        priority: Priority::Medium,
        reliable: true,
        ordered: true,
    },
    ChannelSpec {
        id: 5,
        app: "tpt-album-meta",
        priority: Priority::Low,
        reliable: true,
        ordered: true,
    },
    ChannelSpec {
        id: 6,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 7,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 8,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 9,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 10,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 11,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 12,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 13,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 14,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
    ChannelSpec {
        id: 15,
        app: "tpt-album-blob",
        priority: Priority::Low,
        reliable: false,
        ordered: false,
    },
];

/// Errors from encoding, decoding or routing a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// Fewer bytes than the header, or fewer payload bytes than declared.
    Truncated,
    /// Declared or supplied payload is larger than `MAX_PAYLOAD`.
    PayloadTooLarge(usize),
    /// Bytes remain after the declared payload.
    TrailingBytes { extra: usize },
    /// Channel id is outside `0..CHANNEL_COUNT`.
    UnknownChannel(u8),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Truncated => write!(f, "frame is truncated"),
            FrameError::PayloadTooLarge(n) => {
                write!(
                    f,
                    "payload of {n} bytes exceeds the {MAX_PAYLOAD}-byte limit"
                )
            }
            FrameError::TrailingBytes { extra } => {
                write!(f, "{extra} unexpected bytes after the declared payload")
            }
            FrameError::UnknownChannel(id) => write!(f, "unknown channel id {id}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// A decoded frame that borrows its payload from the input buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshFrame<'a> {
    pub channel_id: u8,
    pub sequence: u32,
    pub payload: &'a [u8],
}

/// Encode one frame into a new buffer.
pub fn encode(channel_id: u8, sequence: u32, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    if channel_id >= CHANNEL_COUNT {
        return Err(FrameError::UnknownChannel(channel_id));
    }
    if payload.len() > MAX_PAYLOAD {
        return Err(FrameError::PayloadTooLarge(payload.len()));
    }
    // Safe: MAX_PAYLOAD fits in u16.
    let len = payload.len() as u16;
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.push(channel_id);
    out.extend_from_slice(&sequence.to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Decode exactly one frame. The whole input must be that frame.
pub fn decode(bytes: &[u8]) -> Result<MeshFrame<'_>, FrameError> {
    if bytes.len() < HEADER_LEN {
        return Err(FrameError::Truncated);
    }
    let channel_id = bytes[0];
    if channel_id >= CHANNEL_COUNT {
        return Err(FrameError::UnknownChannel(channel_id));
    }
    let sequence = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    let declared = u16::from_be_bytes([bytes[5], bytes[6]]) as usize;
    if declared > MAX_PAYLOAD {
        return Err(FrameError::PayloadTooLarge(declared));
    }
    let body = &bytes[HEADER_LEN..];
    if body.len() < declared {
        return Err(FrameError::Truncated);
    }
    if body.len() > declared {
        return Err(FrameError::TrailingBytes {
            extra: body.len() - declared,
        });
    }
    Ok(MeshFrame {
        channel_id,
        sequence,
        payload: body,
    })
}

/// Look up the static spec for a channel id.
pub fn route(channel_id: u8) -> Result<&'static ChannelSpec, FrameError> {
    CHANNELS
        .get(channel_id as usize)
        .ok_or(FrameError::UnknownChannel(channel_id))
}

/// Decode a frame and resolve its channel, without touching the payload.
pub fn demux(bytes: &[u8]) -> Result<(&'static ChannelSpec, MeshFrame<'_>), FrameError> {
    let frame = decode(bytes)?;
    let spec = route(frame.channel_id)?;
    Ok((spec, frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_channel() {
        for id in 0..CHANNEL_COUNT {
            let bytes = encode(id, 42, b"hello").unwrap();
            let frame = decode(&bytes).unwrap();
            assert_eq!(frame.channel_id, id);
            assert_eq!(frame.sequence, 42);
            assert_eq!(frame.payload, b"hello");
        }
    }

    #[test]
    fn header_is_big_endian_and_seven_bytes() {
        let bytes = encode(1, 0x0102_0304, &[9, 8]).unwrap();
        assert_eq!(bytes, vec![1, 1, 2, 3, 4, 0, 2, 9, 8]);
    }

    #[test]
    fn zero_length_payload_is_valid() {
        let bytes = encode(0, 7, &[]).unwrap();
        assert_eq!(bytes.len(), HEADER_LEN);
        let frame = decode(&bytes).unwrap();
        assert!(frame.payload.is_empty());
    }

    #[test]
    fn max_length_payload_is_valid() {
        let payload = vec![0xAB; MAX_PAYLOAD];
        let bytes = encode(6, u32::MAX, &payload).unwrap();
        let frame = decode(&bytes).unwrap();
        assert_eq!(frame.payload.len(), MAX_PAYLOAD);
        assert_eq!(frame.sequence, u32::MAX);
    }

    #[test]
    fn one_byte_over_max_is_rejected_on_encode() {
        let payload = vec![0; MAX_PAYLOAD + 1];
        assert_eq!(
            encode(1, 0, &payload),
            Err(FrameError::PayloadTooLarge(MAX_PAYLOAD + 1))
        );
    }

    #[test]
    fn oversized_declared_length_is_rejected_on_decode() {
        // Declares 60 KiB + 1 bytes, which fits in u16 but breaks the limit.
        let declared = (MAX_PAYLOAD + 1) as u16;
        let mut bytes = vec![1, 0, 0, 0, 0];
        bytes.extend_from_slice(&declared.to_be_bytes());
        bytes.extend(std::iter::repeat_n(0, MAX_PAYLOAD + 1));
        assert_eq!(
            decode(&bytes),
            Err(FrameError::PayloadTooLarge(MAX_PAYLOAD + 1))
        );
    }

    #[test]
    fn truncated_header_is_rejected() {
        for n in 0..HEADER_LEN {
            assert_eq!(decode(&vec![1; n]), Err(FrameError::Truncated), "len {n}");
        }
    }

    #[test]
    fn truncated_payload_is_rejected() {
        let mut bytes = encode(2, 1, b"abcdef").unwrap();
        bytes.truncate(bytes.len() - 1);
        assert_eq!(decode(&bytes), Err(FrameError::Truncated));
    }

    #[test]
    fn trailing_bytes_are_rejected() {
        let mut bytes = encode(2, 1, b"abc").unwrap();
        bytes.extend_from_slice(b"xy");
        assert_eq!(decode(&bytes), Err(FrameError::TrailingBytes { extra: 2 }));
    }

    #[test]
    fn bad_channel_id_is_rejected() {
        assert_eq!(encode(16, 0, &[]), Err(FrameError::UnknownChannel(16)));
        let mut bytes = encode(0, 0, &[]).unwrap();
        bytes[0] = 255;
        assert_eq!(decode(&bytes), Err(FrameError::UnknownChannel(255)));
        assert_eq!(route(16), Err(FrameError::UnknownChannel(16)));
    }

    #[test]
    fn channel_map_matches_spec() {
        assert_eq!(CHANNELS.len(), 16);
        assert_eq!(CHANNELS[1].app, "tpt-chat");
        assert_eq!(CHANNELS[3].app, "tpt-lists");
        assert!(CHANNELS[1].reliable && CHANNELS[1].ordered);
        assert!(!CHANNELS[0].reliable && !CHANNELS[0].ordered);
        for spec in CHANNELS.iter().skip(6) {
            assert!(!spec.reliable && !spec.ordered, "channel {}", spec.id);
            assert_eq!(spec.priority, Priority::Low);
        }
        for (i, spec) in CHANNELS.iter().enumerate() {
            assert_eq!(spec.id as usize, i);
        }
    }

    #[test]
    fn demux_routes_without_parsing_payload() {
        // The payload is garbage, but routing still succeeds.
        let bytes = encode(3, 9, &[0xFF, 0x00, 0x13]).unwrap();
        let (spec, frame) = demux(&bytes).unwrap();
        assert_eq!(spec.app, "tpt-lists");
        assert_eq!(frame.payload, &[0xFF, 0x00, 0x13]);
    }

    #[test]
    fn chat_and_lists_frames_are_independent() {
        // Two frames interleaved on one stream keep their own channels and
        // sequence numbers. Head-of-line blocking is handled in the scheduler.
        let chat = encode(1, 1, b"hi").unwrap();
        let lists = encode(3, 1, b"item").unwrap();
        let (s1, f1) = demux(&chat).unwrap();
        let (s2, f2) = demux(&lists).unwrap();
        assert_eq!((s1.app, f1.sequence), ("tpt-chat", 1));
        assert_eq!((s2.app, f2.sequence), ("tpt-lists", 1));
    }
}
