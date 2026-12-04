// SPDX-License-Identifier: MIT OR Apache-2.0
//! Blob chunking and reassembly for tpt-album (spec section 4).
//!
//! Each chunk is one frame payload on a blob channel (6-15). The payload is:
//!
//! ```text
//! blob_id: [u8; 16] | chunk_index: u32 BE | chunk_count: u32 BE | data
//! ```
//!
//! `data` is at most `MAX_PAYLOAD - CHUNK_HEADER_LEN` bytes, so the whole
//! payload fits in one frame. The receiver tracks which indices arrived in a
//! bitmap, asks for only the missing ones, and verifies a SHA-256 hash before
//! releasing the blob.

use sha2::{Digest, Sha256};

use crate::MAX_PAYLOAD;

/// Length of the blob id (a UUID's 16 bytes; the caller generates it).
pub const BLOB_ID_LEN: usize = 16;
/// Chunk header: blob id + index + count.
pub const CHUNK_HEADER_LEN: usize = BLOB_ID_LEN + 4 + 4;
/// Largest data bytes in one chunk.
pub const CHUNK_DATA_MAX: usize = MAX_PAYLOAD - CHUNK_HEADER_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobError {
    /// Chunk payload is shorter than its header.
    Truncated,
    /// Chunk index is outside `0..chunk_count`.
    IndexOutOfRange { index: u32, count: u32 },
    /// Chunk is for a different blob.
    WrongBlob,
    /// Chunk declares a different total than the first chunk seen.
    CountMismatch { expected: u32, got: u32 },
    /// Some chunks are still missing.
    Incomplete,
    /// Reassembled data does not match the expected hash.
    HashMismatch,
    /// The blob is empty or too large to describe.
    BadSize,
}

impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BlobError::Truncated => write!(f, "chunk is truncated"),
            BlobError::IndexOutOfRange { index, count } => {
                write!(f, "chunk index {index} outside 0..{count}")
            }
            BlobError::WrongBlob => write!(f, "chunk belongs to another blob"),
            BlobError::CountMismatch { expected, got } => {
                write!(f, "chunk count {got} does not match {expected}")
            }
            BlobError::Incomplete => write!(f, "blob is incomplete"),
            BlobError::HashMismatch => write!(f, "blob hash does not match"),
            BlobError::BadSize => write!(f, "blob size is not valid"),
        }
    }
}

impl std::error::Error for BlobError {}

/// Split a blob into chunk payloads, ready for `encode` on a blob channel.
/// An empty blob produces one chunk with no data, so the receiver always has
/// something to complete.
pub fn chunk_blob(blob_id: [u8; BLOB_ID_LEN], data: &[u8]) -> Result<Vec<Vec<u8>>, BlobError> {
    let pieces: Vec<&[u8]> = if data.is_empty() {
        vec![&[][..]]
    } else {
        data.chunks(CHUNK_DATA_MAX).collect()
    };
    let count_u32 = u32::try_from(pieces.len()).map_err(|_| BlobError::BadSize)?;
    let mut out = Vec::with_capacity(pieces.len());
    for (index, piece) in pieces.into_iter().enumerate() {
        let mut payload = Vec::with_capacity(CHUNK_HEADER_LEN + piece.len());
        payload.extend_from_slice(&blob_id);
        payload.extend_from_slice(&(index as u32).to_be_bytes());
        payload.extend_from_slice(&count_u32.to_be_bytes());
        payload.extend_from_slice(piece);
        out.push(payload);
    }
    Ok(out)
}

/// A parsed chunk, borrowing its data from the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub blob_id: [u8; BLOB_ID_LEN],
    pub index: u32,
    pub count: u32,
    pub data: &'a [u8],
}

pub fn parse_chunk(payload: &[u8]) -> Result<Chunk<'_>, BlobError> {
    if payload.len() < CHUNK_HEADER_LEN {
        return Err(BlobError::Truncated);
    }
    let mut blob_id = [0u8; BLOB_ID_LEN];
    blob_id.copy_from_slice(&payload[..BLOB_ID_LEN]);
    let index = u32::from_be_bytes(
        payload[16..20]
            .try_into()
            .map_err(|_| BlobError::Truncated)?,
    );
    let count = u32::from_be_bytes(
        payload[20..24]
            .try_into()
            .map_err(|_| BlobError::Truncated)?,
    );
    if count == 0 || index >= count {
        return Err(BlobError::IndexOutOfRange { index, count });
    }
    Ok(Chunk {
        blob_id,
        index,
        count,
        data: &payload[CHUNK_HEADER_LEN..],
    })
}

/// Result of accepting one chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accepted {
    New,
    Duplicate,
}

/// Reassembles one blob. Keep the receiver across reconnects, and it resumes
/// from the chunks it already has.
#[derive(Debug)]
pub struct BlobReceiver {
    blob_id: [u8; BLOB_ID_LEN],
    count: u32,
    /// Bitmap of received chunks, one bit per index (1 = have it).
    bitmap: Vec<u64>,
    /// Chunk data, stored by index.
    chunks: Vec<Option<Vec<u8>>>,
    received: u32,
    /// Caller-supplied time of the last accepted chunk, for expiry.
    last_activity_ms: u64,
}

impl BlobReceiver {
    /// Start receiving a blob, from the first chunk seen.
    pub fn new(first: &Chunk<'_>, now_ms: u64) -> Result<Self, BlobError> {
        if first.count == 0 {
            return Err(BlobError::BadSize);
        }
        let words = (first.count as usize).div_ceil(64);
        Ok(Self {
            blob_id: first.blob_id,
            count: first.count,
            bitmap: vec![0; words],
            chunks: vec![None; first.count as usize],
            received: 0,
            last_activity_ms: now_ms,
        })
    }

    pub fn blob_id(&self) -> [u8; BLOB_ID_LEN] {
        self.blob_id
    }

    /// Accept one chunk. A duplicate is reported, not treated as an error.
    pub fn accept(&mut self, chunk: &Chunk<'_>, now_ms: u64) -> Result<Accepted, BlobError> {
        if chunk.blob_id != self.blob_id {
            return Err(BlobError::WrongBlob);
        }
        if chunk.count != self.count {
            return Err(BlobError::CountMismatch {
                expected: self.count,
                got: chunk.count,
            });
        }
        if chunk.index >= self.count {
            return Err(BlobError::IndexOutOfRange {
                index: chunk.index,
                count: self.count,
            });
        }
        self.last_activity_ms = now_ms;
        let i = chunk.index as usize;
        let (word, bit) = (i / 64, i % 64);
        if self.bitmap[word] & (1u64 << bit) != 0 {
            return Ok(Accepted::Duplicate);
        }
        self.bitmap[word] |= 1u64 << bit;
        self.chunks[i] = Some(chunk.data.to_vec());
        self.received += 1;
        Ok(Accepted::New)
    }

    pub fn is_complete(&self) -> bool {
        self.received == self.count
    }

    /// Indices still missing. This is the body of a retransmit request on
    /// channel 5.
    pub fn missing(&self) -> Vec<u32> {
        (0..self.count)
            .filter(|&i| self.chunks[i as usize].is_none())
            .collect()
    }

    /// True if nothing arrived for longer than `timeout_ms`. The caller then
    /// drops the receiver to free memory.
    pub fn is_stale(&self, now_ms: u64, timeout_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_activity_ms) > timeout_ms
    }

    /// Join the chunks and check the SHA-256 against the expected hash.
    /// The expected hash arrives on channel 5 with the album metadata.
    pub fn finish(&self, expected_sha256: &[u8; 32]) -> Result<Vec<u8>, BlobError> {
        if !self.is_complete() {
            return Err(BlobError::Incomplete);
        }
        let mut data = Vec::new();
        for chunk in self.chunks.iter().flatten() {
            data.extend_from_slice(chunk);
        }
        let digest = Sha256::digest(&data);
        if digest.as_slice() != expected_sha256 {
            return Err(BlobError::HashMismatch);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [u8; 16] = [7; 16];

    fn blob(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    fn sha(data: &[u8]) -> [u8; 32] {
        Sha256::digest(data).into()
    }

    fn receiver_from(payloads: &[Vec<u8>]) -> BlobReceiver {
        let first = parse_chunk(&payloads[0]).unwrap();
        BlobReceiver::new(&first, 0).unwrap()
    }

    #[test]
    fn five_mb_photo_splits_into_frame_sized_chunks() {
        let data = blob(5 * 1024 * 1024);
        let chunks = chunk_blob(ID, &data).unwrap();
        assert!(chunks.len() >= 85 && chunks.len() <= 90, "{}", chunks.len());
        assert!(chunks.iter().all(|c| c.len() <= MAX_PAYLOAD));
    }

    #[test]
    fn in_order_round_trip() {
        let data = blob(200_000);
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut rx = receiver_from(&chunks);
        for c in &chunks {
            let p = parse_chunk(c).unwrap();
            assert_eq!(rx.accept(&p, 1).unwrap(), Accepted::New);
        }
        assert!(rx.is_complete());
        assert_eq!(rx.finish(&sha(&data)).unwrap(), data);
    }

    #[test]
    fn out_of_order_and_missing_chunks_are_tracked() {
        let data = blob(CHUNK_DATA_MAX * 4 + 10);
        let chunks = chunk_blob(ID, &data).unwrap();
        assert_eq!(chunks.len(), 5);
        let mut rx = receiver_from(&chunks);
        for idx in [4usize, 0, 2] {
            rx.accept(&parse_chunk(&chunks[idx]).unwrap(), 1).unwrap();
        }
        assert_eq!(rx.missing(), vec![1, 3]);
        assert!(!rx.is_complete());
        assert_eq!(rx.finish(&sha(&data)), Err(BlobError::Incomplete));
        for idx in [1usize, 3] {
            rx.accept(&parse_chunk(&chunks[idx]).unwrap(), 2).unwrap();
        }
        assert_eq!(rx.finish(&sha(&data)).unwrap(), data);
    }

    #[test]
    fn duplicates_are_reported_and_harmless() {
        let data = blob(100);
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut rx = receiver_from(&chunks);
        let p = parse_chunk(&chunks[0]).unwrap();
        assert_eq!(rx.accept(&p, 1).unwrap(), Accepted::New);
        assert_eq!(rx.accept(&p, 2).unwrap(), Accepted::Duplicate);
        assert_eq!(rx.finish(&sha(&data)).unwrap(), data);
    }

    #[test]
    fn resume_after_reconnect_keeps_received_chunks() {
        let data = blob(CHUNK_DATA_MAX * 3);
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut rx = receiver_from(&chunks);
        rx.accept(&parse_chunk(&chunks[0]).unwrap(), 1).unwrap();
        // Connection drops here. The receiver is kept, and only the rest is re-requested.
        assert_eq!(rx.missing(), vec![1, 2]);
        for idx in rx.missing() {
            rx.accept(&parse_chunk(&chunks[idx as usize]).unwrap(), 5)
                .unwrap();
        }
        assert_eq!(rx.finish(&sha(&data)).unwrap(), data);
    }

    #[test]
    fn hash_mismatch_is_rejected() {
        let data = blob(50);
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut rx = receiver_from(&chunks);
        rx.accept(&parse_chunk(&chunks[0]).unwrap(), 1).unwrap();
        assert_eq!(rx.finish(&[0; 32]), Err(BlobError::HashMismatch));
    }

    #[test]
    fn empty_blob_is_one_chunk() {
        let chunks = chunk_blob(ID, &[]).unwrap();
        assert_eq!(chunks.len(), 1);
        let mut rx = receiver_from(&chunks);
        rx.accept(&parse_chunk(&chunks[0]).unwrap(), 1).unwrap();
        assert_eq!(rx.finish(&sha(&[])).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn wrong_blob_and_count_mismatch_are_rejected() {
        let data = blob(CHUNK_DATA_MAX * 2);
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut rx = receiver_from(&chunks);
        let other = chunk_blob([9; 16], &data).unwrap();
        assert_eq!(
            rx.accept(&parse_chunk(&other[0]).unwrap(), 1),
            Err(BlobError::WrongBlob)
        );
        let short = chunk_blob(ID, &blob(10)).unwrap();
        assert_eq!(
            rx.accept(&parse_chunk(&short[0]).unwrap(), 1),
            Err(BlobError::CountMismatch {
                expected: 2,
                got: 1
            })
        );
    }

    #[test]
    fn malformed_chunks_are_rejected() {
        assert_eq!(parse_chunk(&[0; 10]), Err(BlobError::Truncated));
        let mut bad = vec![0u8; CHUNK_HEADER_LEN];
        bad[16..20].copy_from_slice(&5u32.to_be_bytes());
        bad[20..24].copy_from_slice(&2u32.to_be_bytes());
        assert_eq!(
            parse_chunk(&bad),
            Err(BlobError::IndexOutOfRange { index: 5, count: 2 })
        );
    }

    #[test]
    fn stale_blobs_are_detected() {
        let chunks = chunk_blob(ID, &blob(10)).unwrap();
        let rx = receiver_from(&chunks);
        assert!(!rx.is_stale(1_000, 60_000));
        assert!(rx.is_stale(120_000, 60_000));
    }
}
