// SPDX-License-Identifier: MIT OR Apache-2.0
//! Peer authentication with Noise XX (spec section 1 and Phase 4).
//!
//! Pattern: `Noise_XX_25519_ChaChaPoly_BLAKE2s`, run with the pure-Rust `snow`
//! backend (no `ring`). Both sides learn the other's static public key during
//! the handshake. XX on its own does not say whether that key is trusted, so
//! callers check it against a pinned set with `PeerTrust`.

use snow::{Builder, HandshakeState, TransportState};

pub const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
/// Largest Noise message the handshake sends (snow's limit).
const MAX_MSG: usize = 65535;

#[derive(Debug)]
pub enum NoiseError {
    Snow(snow::Error),
    /// The handshake finished, but the remote key is not in the trusted set.
    UntrustedPeer,
    /// A handshake step was requested after it finished, or before it was due.
    WrongStep,
}

impl From<snow::Error> for NoiseError {
    fn from(e: snow::Error) -> Self {
        NoiseError::Snow(e)
    }
}

impl std::fmt::Display for NoiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoiseError::Snow(e) => write!(f, "noise error: {e}"),
            NoiseError::UntrustedPeer => write!(f, "peer static key is not trusted"),
            NoiseError::WrongStep => write!(f, "handshake step out of order"),
        }
    }
}

impl std::error::Error for NoiseError {}

/// A device's long-term static identity.
pub struct Identity {
    pub public: Vec<u8>,
    private: Vec<u8>,
}

impl Identity {
    /// Restore an identity from stored keys (for example, from IndexedDB).
    pub fn from_parts(public: Vec<u8>, private: Vec<u8>) -> Self {
        Self { public, private }
    }

    /// The private key, for persistence. Handle with care: anyone holding it
    /// can impersonate this device.
    pub fn private_key(&self) -> &[u8] {
        &self.private
    }

    pub fn generate() -> Result<Self, NoiseError> {
        let kp = Builder::new(PATTERN.parse().expect("valid pattern")).generate_keypair()?;
        Ok(Self {
            public: kp.public,
            private: kp.private,
        })
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Identity {{ public: {} bytes, private: <redacted> }}",
            self.public.len()
        )
    }
}

/// Set of remote static keys this device has approved.
#[derive(Debug, Default, Clone)]
pub struct PeerTrust {
    trusted: Vec<Vec<u8>>,
}

impl PeerTrust {
    pub fn new() -> Self {
        Self::default()
    }

    /// Approve a peer's static key (the "approve a new peer" action).
    pub fn pin(&mut self, public: &[u8]) {
        if !self.is_trusted(public) {
            self.trusted.push(public.to_vec());
        }
    }

    /// Revoke a peer (the "revoke a peer" action).
    pub fn revoke(&mut self, public: &[u8]) {
        self.trusted.retain(|k| k != public);
    }

    pub fn is_trusted(&self, public: &[u8]) -> bool {
        self.trusted.iter().any(|k| k == public)
    }
}

/// One side of a Noise XX handshake.
pub struct Handshake {
    state: HandshakeState,
    initiator: bool,
    /// Messages exchanged so far. XX has three.
    step: u8,
}

impl Handshake {
    pub fn initiator(identity: &Identity) -> Result<Self, NoiseError> {
        Self::build(identity, true)
    }

    pub fn responder(identity: &Identity) -> Result<Self, NoiseError> {
        Self::build(identity, false)
    }

    fn build(identity: &Identity, initiator: bool) -> Result<Self, NoiseError> {
        let builder = Builder::new(PATTERN.parse().expect("valid pattern"))
            .local_private_key(&identity.private)?;
        let state = if initiator {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        Ok(Self {
            state,
            initiator,
            step: 0,
        })
    }

    /// Produce the next outgoing handshake message.
    /// The initiator sends messages 1 and 3. The responder sends message 2.
    pub fn write(&mut self) -> Result<Vec<u8>, NoiseError> {
        let my_turn = matches!(
            (self.initiator, self.step),
            (true, 0) | (true, 2) | (false, 1)
        );
        if !my_turn || self.state.is_handshake_finished() {
            return Err(NoiseError::WrongStep);
        }
        let mut buf = vec![0u8; MAX_MSG];
        let n = self.state.write_message(&[], &mut buf)?;
        buf.truncate(n);
        self.step += 1;
        Ok(buf)
    }

    /// Consume the next incoming handshake message.
    pub fn read(&mut self, message: &[u8]) -> Result<(), NoiseError> {
        let my_turn = matches!(
            (self.initiator, self.step),
            (false, 0) | (false, 2) | (true, 1)
        );
        if !my_turn || self.state.is_handshake_finished() {
            return Err(NoiseError::WrongStep);
        }
        let mut buf = vec![0u8; MAX_MSG];
        self.state.read_message(message, &mut buf)?;
        self.step += 1;
        Ok(())
    }

    pub fn is_finished(&self) -> bool {
        self.state.is_handshake_finished()
    }

    /// The remote static key. Known once the handshake has finished.
    pub fn remote_public(&self) -> Option<Vec<u8>> {
        self.state.get_remote_static().map(|k| k.to_vec())
    }

    /// Finish the handshake. Fails unless the remote key is trusted. On
    /// success the transport is ready for app traffic.
    pub fn finish(self, trust: &PeerTrust) -> Result<Session, NoiseError> {
        if !self.state.is_handshake_finished() {
            return Err(NoiseError::WrongStep);
        }
        let remote = self
            .state
            .get_remote_static()
            .ok_or(NoiseError::UntrustedPeer)?
            .to_vec();
        if !trust.is_trusted(&remote) {
            return Err(NoiseError::UntrustedPeer);
        }
        let transport = self.state.into_transport_mode()?;
        Ok(Session {
            transport,
            remote_public: remote,
        })
    }
}

/// An encrypted channel to one authenticated peer.
pub struct Session {
    transport: TransportState,
    remote_public: Vec<u8>,
}

impl Session {
    pub fn remote_public(&self) -> &[u8] {
        &self.remote_public
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut buf = vec![0u8; plaintext.len() + 16];
        let n = self.transport.write_message(plaintext, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    pub fn open(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut buf = vec![0u8; ciphertext.len()];
        let n = self.transport.read_message(ciphertext, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }
}

/// Run a full handshake between two in-memory peers. Used in tests and as a
/// reference for the wire flow.
#[cfg(test)]
fn run(
    a: &Identity,
    b: &Identity,
    a_trust: &PeerTrust,
    b_trust: &PeerTrust,
) -> Result<(Session, Session), NoiseError> {
    let mut init = Handshake::initiator(a)?;
    let mut resp = Handshake::responder(b)?;
    let m1 = init.write()?;
    resp.read(&m1)?;
    let m2 = resp.write()?;
    init.read(&m2)?;
    let m3 = init.write()?;
    resp.read(&m3)?;
    Ok((init.finish(a_trust)?, resp.finish(b_trust)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Identity, Identity) {
        (Identity::generate().unwrap(), Identity::generate().unwrap())
    }

    #[test]
    fn handshake_with_pinned_peers_succeeds_and_exchanges_data() {
        let (a, b) = pair();
        let mut ta = PeerTrust::new();
        ta.pin(&b.public);
        let mut tb = PeerTrust::new();
        tb.pin(&a.public);
        let (mut sa, mut sb) = run(&a, &b, &ta, &tb).unwrap();
        assert_eq!(sa.remote_public(), b.public.as_slice());
        assert_eq!(sb.remote_public(), a.public.as_slice());

        let ct = sa.seal(b"chat: hello").unwrap();
        assert_ne!(&ct[..], b"chat: hello");
        assert_eq!(sb.open(&ct).unwrap(), b"chat: hello");
    }

    #[test]
    fn mitm_with_unpinned_key_is_rejected() {
        let (a, b) = pair();
        let mallory = Identity::generate().unwrap();
        // Alice expects Bob, but the peer on the wire is Mallory.
        let mut ta = PeerTrust::new();
        ta.pin(&b.public);
        let mut tb = PeerTrust::new();
        tb.pin(&a.public);
        let mut init = Handshake::initiator(&a).unwrap();
        let mut resp = Handshake::responder(&mallory).unwrap();
        let m1 = init.write().unwrap();
        resp.read(&m1).unwrap();
        let m2 = resp.write().unwrap();
        init.read(&m2).unwrap();
        let m3 = init.write().unwrap();
        resp.read(&m3).unwrap();
        assert!(matches!(init.finish(&ta), Err(NoiseError::UntrustedPeer)));
    }

    #[test]
    fn steps_out_of_order_are_rejected() {
        let (a, _b) = pair();
        let mut init = Handshake::initiator(&a).unwrap();
        // The initiator must send first, so it cannot read first.
        assert!(matches!(init.read(&[0; 8]), Err(NoiseError::WrongStep)));
        let mut resp = Handshake::responder(&a).unwrap();
        assert!(matches!(resp.write(), Err(NoiseError::WrongStep)));
    }

    #[test]
    fn tampered_message_fails_the_handshake() {
        let (a, b) = pair();
        let mut init = Handshake::initiator(&a).unwrap();
        let mut resp = Handshake::responder(&b).unwrap();
        let m1 = init.write().unwrap();
        resp.read(&m1).unwrap();
        let mut m2 = resp.write().unwrap();
        let last = m2.len() - 1;
        m2[last] ^= 0x01;
        assert!(init.read(&m2).is_err());
    }

    #[test]
    fn revoked_peer_is_rejected() {
        let (a, b) = pair();
        let mut ta = PeerTrust::new();
        ta.pin(&b.public);
        ta.revoke(&b.public);
        let mut tb = PeerTrust::new();
        tb.pin(&a.public);
        assert!(matches!(
            run(&a, &b, &ta, &tb),
            Err(NoiseError::UntrustedPeer)
        ));
    }

    #[test]
    fn fresh_sessions_use_fresh_ephemeral_keys() {
        let (a, b) = pair();
        let mut ta = PeerTrust::new();
        ta.pin(&b.public);
        let mut tb = PeerTrust::new();
        tb.pin(&a.public);
        let (mut s1, _) = run(&a, &b, &ta, &tb).unwrap();
        let (mut s2, _) = run(&a, &b, &ta, &tb).unwrap();
        assert_ne!(s1.seal(b"same").unwrap(), s2.seal(b"same").unwrap());
    }
}
