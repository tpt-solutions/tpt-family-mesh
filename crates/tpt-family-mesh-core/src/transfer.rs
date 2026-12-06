// SPDX-License-Identifier: MIT OR Apache-2.0
//! Blob transfer control: retransmit requests (channel 5) and cleanup of
//! abandoned transfers (spec section 4.1 and Phase 6).

use std::collections::HashMap;

use crate::blob::{parse_chunk, Accepted, BlobError, BlobReceiver, BLOB_ID_LEN};

/// Most indices one retransmit request may carry. Keeps the message well
/// inside one 60 KB frame.
pub const MAX_REQUEST_INDICES: usize = 10_000;

/// Asks the sender to resend only the missing chunks of one blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetransmitRequest {
    pub blob_id: [u8; BLOB_ID_LEN],
    pub missing: Vec<u32>,
}

impl RetransmitRequest {
    /// Wire form: blob_id (16) | count u16 BE | indices u32 BE each.
    pub fn encode(&self) -> Result<Vec<u8>, BlobError> {
        if self.missing.len() > MAX_REQUEST_INDICES {
            return Err(BlobError::BadSize);
        }
        let mut out = Vec::with_capacity(BLOB_ID_LEN + 2 + 4 * self.missing.len());
        out.extend_from_slice(&self.blob_id);
        out.extend_from_slice(&(self.missing.len() as u16).to_be_bytes());
        for idx in &self.missing {
            out.extend_from_slice(&idx.to_be_bytes());
        }
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, BlobError> {
        if bytes.len() < BLOB_ID_LEN + 2 {
            return Err(BlobError::Truncated);
        }
        let mut blob_id = [0u8; BLOB_ID_LEN];
        blob_id.copy_from_slice(&bytes[..BLOB_ID_LEN]);
        let count = u16::from_be_bytes([bytes[BLOB_ID_LEN], bytes[BLOB_ID_LEN + 1]]) as usize;
        let body = &bytes[BLOB_ID_LEN + 2..];
        if body.len() != 4 * count {
            return Err(BlobError::Truncated);
        }
        let missing = body
            .chunks_exact(4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(Self { blob_id, missing })
    }
}

/// All blob transfers in progress on this device.
#[derive(Debug)]
pub struct BlobTable {
    transfers: HashMap<[u8; BLOB_ID_LEN], BlobReceiver>,
    timeout_ms: u64,
}

impl BlobTable {
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            transfers: HashMap::new(),
            timeout_ms,
        }
    }

    /// Accept one chunk payload from a blob channel.
    pub fn accept_payload(&mut self, payload: &[u8], now_ms: u64) -> Result<Accepted, BlobError> {
        let chunk = parse_chunk(payload)?;
        if let Some(rx) = self.transfers.get_mut(&chunk.blob_id) {
            return rx.accept(&chunk, now_ms);
        }
        let mut rx = BlobReceiver::new(&chunk, now_ms)?;
        let result = rx.accept(&chunk, now_ms)?;
        self.transfers.insert(chunk.blob_id, rx);
        Ok(result)
    }

    pub fn get(&self, blob_id: &[u8; BLOB_ID_LEN]) -> Option<&BlobReceiver> {
        self.transfers.get(blob_id)
    }

    /// Remove a finished or abandoned transfer and return it.
    pub fn take(&mut self, blob_id: &[u8; BLOB_ID_LEN]) -> Option<BlobReceiver> {
        self.transfers.remove(blob_id)
    }

    /// Drop transfers with no activity for longer than the timeout. Returns
    /// how many were removed.
    pub fn sweep(&mut self, now_ms: u64) -> usize {
        let timeout = self.timeout_ms;
        let before = self.transfers.len();
        self.transfers.retain(|_, rx| !rx.is_stale(now_ms, timeout));
        before - self.transfers.len()
    }

    /// Retransmit requests for every transfer that is not complete yet.
    pub fn pending_requests(&self) -> Vec<RetransmitRequest> {
        self.transfers
            .values()
            .filter(|rx| !rx.is_complete())
            .map(|rx| RetransmitRequest {
                blob_id: rx.blob_id(),
                missing: rx.missing(),
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.transfers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.transfers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::{chunk_blob, CHUNK_DATA_MAX};

    const ID: [u8; 16] = [3; 16];

    #[test]
    fn retransmit_request_round_trip() {
        let req = RetransmitRequest {
            blob_id: ID,
            missing: vec![0, 5, 77],
        };
        let bytes = req.encode().unwrap();
        assert_eq!(RetransmitRequest::decode(&bytes).unwrap(), req);
    }

    #[test]
    fn retransmit_request_rejects_bad_lengths() {
        assert_eq!(
            RetransmitRequest::decode(&[0; 5]),
            Err(BlobError::Truncated)
        );
        let mut bytes = RetransmitRequest {
            blob_id: ID,
            missing: vec![1, 2],
        }
        .encode()
        .unwrap();
        bytes.pop();
        assert_eq!(RetransmitRequest::decode(&bytes), Err(BlobError::Truncated));
        let too_many = RetransmitRequest {
            blob_id: ID,
            missing: vec![0; MAX_REQUEST_INDICES + 1],
        };
        assert_eq!(too_many.encode(), Err(BlobError::BadSize));
    }

    #[test]
    fn table_reassembles_out_of_order_and_reports_missing() {
        let data = vec![9u8; CHUNK_DATA_MAX * 3];
        let chunks = chunk_blob(ID, &data).unwrap();
        let mut table = BlobTable::new(60_000);
        table.accept_payload(&chunks[2], 0).unwrap();
        let reqs = table.pending_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].missing, vec![0, 1]);

        table.accept_payload(&chunks[0], 1).unwrap();
        table.accept_payload(&chunks[1], 2).unwrap();
        assert!(table.pending_requests().is_empty());
        let rx = table.take(&ID).unwrap();
        assert_eq!(rx.finish(&sha(&data)).unwrap(), data);
        assert!(table.is_empty());
    }

    #[test]
    fn abandoned_transfers_are_swept() {
        let chunks = chunk_blob(ID, &vec![1u8; CHUNK_DATA_MAX * 2]).unwrap();
        let mut table = BlobTable::new(1_000);
        table.accept_payload(&chunks[0], 0).unwrap();
        assert_eq!(table.sweep(500), 0);
        assert_eq!(table.sweep(2_000), 1);
        assert!(table.get(&ID).is_none());
    }

    #[test]
    fn activity_keeps_a_transfer_alive() {
        let chunks = chunk_blob(ID, &vec![1u8; CHUNK_DATA_MAX * 2]).unwrap();
        let mut table = BlobTable::new(1_000);
        table.accept_payload(&chunks[0], 0).unwrap();
        table.accept_payload(&chunks[1], 900).unwrap();
        // The last chunk completed the blob. Even if it is swept, nothing was lost.
        assert_eq!(table.sweep(1_500), 0);
    }

    fn sha(data: &[u8]) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::digest(data).into()
    }
}
