// SPDX-License-Identifier: MIT OR Apache-2.0
//! Application-layer encryption for tpt-vault (spec section 5).
//!
//! - Key: Argon2id(passphrase, per-vault random salt) -> 256-bit key.
//! - Cipher: XChaCha20-Poly1305 with a fresh random 192-bit nonce per message.
//! - Sealed format: `nonce (24 bytes) || ciphertext || tag (16 bytes)`.
//!
//! The key is zeroed on drop. It is never written anywhere by this module.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroize;

pub const SALT_LEN: usize = 16;
pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const TAG_LEN: usize = 16;

/// Argon2id cost: 19 MiB memory, 2 passes, 1 lane. This is the OWASP minimum
/// for Argon2id. Phone timing is measured in Phase 7 and may raise it.
const ARGON2_M_KIB: u32 = 19 * 1024;
const ARGON2_T: u32 = 2;
const ARGON2_P: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultError {
    /// Random bytes were unavailable.
    Random,
    /// Argon2 rejected its parameters or inputs.
    Kdf,
    /// Sealed data is shorter than nonce plus tag.
    Truncated,
    /// Authentication failed: wrong passphrase, wrong key, or tampered data.
    /// The error does not say which, so it gives no oracle.
    Decrypt,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Random => write!(f, "random source unavailable"),
            VaultError::Kdf => write!(f, "key derivation failed"),
            VaultError::Truncated => write!(f, "sealed data is truncated"),
            VaultError::Decrypt => {
                write!(f, "could not decrypt (wrong passphrase or corrupt data)")
            }
        }
    }
}

impl std::error::Error for VaultError {}

/// A 256-bit vault key. Zeroed when dropped. Debug output is redacted.
pub struct VaultKey([u8; KEY_LEN]);

impl Drop for VaultKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey(<redacted>)")
    }
}

/// A fresh random salt for a new vault. Stored with the ciphertext.
pub fn new_salt() -> Result<[u8; SALT_LEN], VaultError> {
    let mut salt = [0u8; SALT_LEN];
    getrandom::getrandom(&mut salt).map_err(|_| VaultError::Random)?;
    Ok(salt)
}

/// Derive the vault key from a passphrase and the vault's salt.
pub fn derive_key(passphrase: &[u8], salt: &[u8; SALT_LEN]) -> Result<VaultKey, VaultError> {
    let params = Params::new(ARGON2_M_KIB, ARGON2_T, ARGON2_P, Some(KEY_LEN))
        .map_err(|_| VaultError::Kdf)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(passphrase, salt, &mut out)
        .map_err(|_| VaultError::Kdf)?;
    Ok(VaultKey(out))
}

/// Encrypt one message under a fresh random nonce.
pub fn seal(key: &VaultKey, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce).map_err(|_| VaultError::Random)?;
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&nonce), plaintext)
        .map_err(|_| VaultError::Decrypt)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypt and authenticate one sealed message.
pub fn open(key: &VaultKey, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
    if sealed.len() < NONCE_LEN + TAG_LEN {
        return Err(VaultError::Truncated);
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    cipher
        .decrypt(XNonce::from_slice(nonce), ciphertext)
        .map_err(|_| VaultError::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn key(pass: &str, salt: &[u8; SALT_LEN]) -> VaultKey {
        derive_key(pass.as_bytes(), salt).unwrap()
    }

    #[test]
    fn round_trip_with_correct_passphrase() {
        let salt = [1u8; SALT_LEN];
        let k = key("GrandmasRecipe2026!", &salt);
        let sealed = seal(&k, b"wifi password: hunter2").unwrap();
        assert_eq!(open(&k, &sealed).unwrap(), b"wifi password: hunter2");
    }

    #[test]
    fn wrong_passphrase_fails_cleanly() {
        let salt = [1u8; SALT_LEN];
        let sealed = seal(&key("right horse battery", &salt), b"secret").unwrap();
        assert_eq!(
            open(&key("wrong horse battery", &salt), &sealed),
            Err(VaultError::Decrypt)
        );
    }

    #[test]
    fn different_salt_gives_different_key() {
        let k1 = key("same", &[1u8; SALT_LEN]);
        let sealed = seal(&k1, b"data").unwrap();
        assert_eq!(
            open(&key("same", &[2u8; SALT_LEN]), &sealed),
            Err(VaultError::Decrypt)
        );
    }

    #[test]
    fn tampering_is_detected() {
        let salt = [3u8; SALT_LEN];
        let k = key("pw", &salt);
        let mut sealed = seal(&k, b"payload").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        assert_eq!(open(&k, &sealed), Err(VaultError::Decrypt));
    }

    #[test]
    fn truncated_input_is_rejected() {
        let k = key("pw", &[4u8; SALT_LEN]);
        assert_eq!(
            open(&k, &[0u8; NONCE_LEN + TAG_LEN - 1]),
            Err(VaultError::Truncated)
        );
    }

    #[test]
    fn nonces_are_unique_per_message() {
        let k = key("pw", &[5u8; SALT_LEN]);
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let sealed = seal(&k, b"same plaintext").unwrap();
            assert!(seen.insert(sealed[..NONCE_LEN].to_vec()), "nonce reused");
        }
    }

    #[test]
    fn same_plaintext_produces_different_ciphertext() {
        let k = key("pw", &[6u8; SALT_LEN]);
        let a = seal(&k, b"x").unwrap();
        let b = seal(&k, b"x").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn key_debug_is_redacted() {
        let k = key("pw", &[7u8; SALT_LEN]);
        assert_eq!(format!("{k:?}"), "VaultKey(<redacted>)");
    }

    #[test]
    fn fresh_salts_differ() {
        assert_ne!(new_salt().unwrap(), new_salt().unwrap());
    }
}
