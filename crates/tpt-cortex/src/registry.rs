// SPDX-License-Identifier: MIT OR Apache-2.0
//! Online peer registry and signal relay.
//!
//! One device has one live connection. A newer connection for the same peer id
//! replaces the older one, because a device that reconnects usually means the
//! old socket is already dead, and the server may not have noticed yet. Anyone
//! who passes authentication holds the family key, so this does not widen the
//! trust boundary.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use tokio::sync::mpsc;

use crate::protocol::ServerMsg;

/// Queue depth per connected peer. A peer that falls this far behind is
/// dropped from delivery, not allowed to stall the server.
pub const OUTBOX_DEPTH: usize = 64;

/// Default peer limit for a family mesh.
pub const DEFAULT_MAX_PEERS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterError {
    /// The registry is at its peer limit.
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayError {
    /// The target is not online.
    Offline,
    /// The target's outbox is full.
    Busy,
}

pub type Outbox = mpsc::Sender<ServerMsg>;

struct Entry {
    session: u64,
    outbox: Outbox,
}

#[derive(Default)]
struct Inner {
    peers: HashMap<String, Entry>,
    next_session: u64,
}

pub struct Registry {
    inner: Mutex<Inner>,
    max_peers: usize,
}

impl Registry {
    pub fn new(max_peers: usize) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            max_peers,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Add a peer and tell everyone else. A previous connection for the same
    /// peer id is told it was replaced, then dropped. Returns the session id for
    /// this connection (pass it back to `unregister`) and the other peers' ids.
    pub fn register(
        &self,
        peer_id: &str,
        outbox: Outbox,
    ) -> Result<(u64, Vec<String>), RegisterError> {
        let mut inner = self.lock();
        let replacing = inner.peers.contains_key(peer_id);
        if !replacing && inner.peers.len() >= self.max_peers {
            return Err(RegisterError::Full);
        }
        inner.next_session += 1;
        let session = inner.next_session;
        if let Some(old) = inner
            .peers
            .insert(peer_id.to_string(), Entry { session, outbox })
        {
            // Best effort. The old connection is closing either way.
            let _ = old.outbox.try_send(ServerMsg::Error {
                message: "replaced by a newer connection".into(),
            });
        }
        let list = sorted_ids(&inner.peers);
        broadcast_peers(&inner.peers, peer_id, &list);
        let others = list.into_iter().filter(|p| p != peer_id).collect();
        Ok((session, others))
    }

    /// Remove a peer and tell the rest. Only removes the entry if it belongs to
    /// `session`, so a replaced connection cannot remove its successor.
    pub fn unregister(&self, peer_id: &str, session: u64) {
        let mut inner = self.lock();
        let owns = inner
            .peers
            .get(peer_id)
            .is_some_and(|e| e.session == session);
        if owns {
            inner.peers.remove(peer_id);
            let list = sorted_ids(&inner.peers);
            broadcast_peers(&inner.peers, peer_id, &list);
        }
    }

    /// Deliver a signal from `from` to `to`. The server sets `from`.
    pub fn relay(&self, from: &str, to: &str, payload: Value) -> Result<(), RelayError> {
        let inner = self.lock();
        let entry = inner.peers.get(to).ok_or(RelayError::Offline)?;
        entry
            .outbox
            .try_send(ServerMsg::Signal {
                from: from.to_string(),
                payload,
            })
            .map_err(|_| RelayError::Busy)
    }

    pub fn peer_ids(&self) -> Vec<String> {
        sorted_ids(&self.lock().peers)
    }

    pub fn len(&self) -> usize {
        self.lock().peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn sorted_ids(peers: &HashMap<String, Entry>) -> Vec<String> {
    let mut ids: Vec<String> = peers.keys().cloned().collect();
    ids.sort();
    ids
}

/// Send the current list to every peer except `skip`. A full outbox just
/// misses this update. The next change sends a fresh list.
fn broadcast_peers(peers: &HashMap<String, Entry>, skip: &str, list: &[String]) {
    for (id, entry) in peers {
        if id == skip {
            continue;
        }
        let own: Vec<String> = list.iter().filter(|p| *p != id).cloned().collect();
        let _ = entry.outbox.try_send(ServerMsg::Peers { peers: own });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chan() -> (Outbox, mpsc::Receiver<ServerMsg>) {
        mpsc::channel(OUTBOX_DEPTH)
    }

    #[test]
    fn register_returns_others_and_notifies_them() {
        let r = Registry::new(10);
        let (a_tx, mut a_rx) = chan();
        let (b_tx, _b_rx) = chan();
        assert_eq!(r.register("alice", a_tx).unwrap().1, Vec::<String>::new());
        assert_eq!(
            r.register("bob", b_tx).unwrap().1,
            vec!["alice".to_string()]
        );
        match a_rx.try_recv().unwrap() {
            ServerMsg::Peers { peers } => assert_eq!(peers, vec!["bob".to_string()]),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn newer_connection_replaces_the_old_one() {
        let r = Registry::new(10);
        let (a1, mut rx1) = chan();
        let (a2, _rx2) = chan();
        let (s1, _) = r.register("alice", a1).unwrap();
        let (s2, _) = r.register("alice", a2).unwrap();
        assert_ne!(s1, s2);
        assert_eq!(r.len(), 1);
        // The old connection hears why, and its channel closes after that.
        let mut said = false;
        while let Ok(m) = rx1.try_recv() {
            if let ServerMsg::Error { message } = m {
                said = message.contains("replaced");
            }
        }
        assert!(said);
    }

    #[test]
    fn stale_session_cannot_remove_its_successor() {
        let r = Registry::new(10);
        let (a1, _rx1) = chan();
        let (a2, _rx2) = chan();
        let (s1, _) = r.register("alice", a1).unwrap();
        let (_s2, _) = r.register("alice", a2).unwrap();
        r.unregister("alice", s1);
        assert_eq!(r.peer_ids(), vec!["alice".to_string()]);
    }

    #[test]
    fn peer_limit_is_enforced() {
        let r = Registry::new(1);
        let (a, _ra) = chan();
        let (b, _rb) = chan();
        r.register("alice", a).unwrap();
        assert_eq!(r.register("bob", b).unwrap_err(), RegisterError::Full);
    }

    #[test]
    fn relay_sets_from_and_passes_payload() {
        let r = Registry::new(10);
        let (a, _ra) = chan();
        let (b, mut rb) = chan();
        r.register("alice", a).unwrap();
        r.register("bob", b).unwrap();
        r.relay("alice", "bob", json!({"sdp":"offer"})).unwrap();
        // Bob joined second, so his queue also holds Alice's join update.
        // The loop below skips everything except the signal.
        let mut got = None;
        while let Ok(m) = rb.try_recv() {
            if let ServerMsg::Signal { from, payload } = m {
                got = Some((from, payload));
            }
        }
        assert_eq!(got, Some(("alice".into(), json!({"sdp":"offer"}))));
    }

    #[test]
    fn relay_to_offline_peer_fails() {
        let r = Registry::new(10);
        let (a, _ra) = chan();
        r.register("alice", a).unwrap();
        assert_eq!(
            r.relay("alice", "ghost", json!({})),
            Err(RelayError::Offline)
        );
    }

    #[test]
    fn unregister_notifies_remaining_peers() {
        let r = Registry::new(10);
        let (a, mut ra) = chan();
        let (b, _rb) = chan();
        r.register("alice", a).unwrap();
        let (sb, _) = r.register("bob", b).unwrap();
        ra.try_recv().ok(); // drain the join update
        r.unregister("bob", sb);
        match ra.try_recv().unwrap() {
            ServerMsg::Peers { peers } => assert!(peers.is_empty()),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(r.peer_ids(), vec!["alice".to_string()]);
    }

    #[test]
    fn slow_peer_gets_busy_not_a_stall() {
        let r = Registry::new(10);
        let (a, _ra) = chan();
        let (b, _rb) = chan();
        r.register("alice", a).unwrap();
        r.register("bob", b).unwrap();
        let mut busy = false;
        for _ in 0..(OUTBOX_DEPTH * 2) {
            if r.relay("alice", "bob", json!({})) == Err(RelayError::Busy) {
                busy = true;
                break;
            }
        }
        assert!(busy);
    }
}
