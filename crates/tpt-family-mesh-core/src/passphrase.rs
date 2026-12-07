// SPDX-License-Identifier: MIT OR Apache-2.0
//! Passphrase strength checks and passphrase change (spec section 5, Phase 7).
//!
//! The strength check is a heuristic. It catches short, repetitive, and common
//! passphrases. It does not estimate guessing resistance the way zxcvbn does.
//! The UI should show its warnings, and should not treat "Strong" as a
//! guarantee against offline attacks.

use crate::vault::{VaultError, VaultKey};

/// Passwords that are common enough to reject outright.
const COMMON: &[&str] = &[
    "password", "passw0rd", "123456", "12345678", "qwerty", "letmein", "welcome", "admin",
    "family", "iloveyou",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    Weak,
    Fair,
    Strong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrengthReport {
    pub strength: Strength,
    pub warnings: Vec<&'static str>,
}

/// Check a passphrase and return its strength with the reasons.
pub fn check(passphrase: &str) -> StrengthReport {
    let mut warnings = Vec::new();
    let chars: Vec<char> = passphrase.chars().collect();
    let len = chars.len();
    let lower = passphrase.to_lowercase();

    if COMMON.iter().any(|c| lower.contains(c)) {
        warnings.push("contains a common word or password");
    }
    if len > 0 && chars.iter().all(|&c| c == chars[0]) {
        warnings.push("is one character repeated");
    }
    if is_sequential(&chars) {
        warnings.push("is a simple sequence");
    }

    let classes = [
        chars.iter().any(|c| c.is_lowercase()),
        chars.iter().any(|c| c.is_uppercase()),
        chars.iter().any(|c| c.is_ascii_digit()),
        chars.iter().any(|c| !c.is_alphanumeric()),
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    if classes < 3 {
        warnings.push("mixes fewer than three of: lowercase, uppercase, digits, symbols");
    }

    let mut strength = if len < 12 {
        warnings.push("is shorter than 12 characters");
        Strength::Weak
    } else if len < 16 {
        warnings.push("is under 16 characters; a longer passphrase is safer");
        Strength::Fair
    } else {
        Strength::Strong
    };

    // Any repetition, common word, or weak character mix caps the rating.
    if !warnings.is_empty() && strength == Strength::Strong {
        strength = Strength::Fair;
    }
    if warnings
        .iter()
        .any(|w| w.contains("common") || w.contains("repeated") || w.contains("sequence"))
    {
        strength = Strength::Weak;
    }

    StrengthReport { strength, warnings }
}

fn is_sequential(chars: &[char]) -> bool {
    if chars.len() < 4 {
        return false;
    }
    let step = chars[1] as i32 - chars[0] as i32;
    if step == 0 || step.abs() > 1 {
        return false;
    }
    chars.windows(2).all(|w| w[1] as i32 - w[0] as i32 == step)
}

/// Re-encrypt every sealed item from the old key to the new key. Each item is
/// bound to its entry id as associated data, as in the vault itself, so the id
/// is needed to open it and to seal it again. The caller derives the new key
/// from the new passphrase and a new salt. It must write the results, and the
/// new salt, in one transaction, or the vault is left half-migrated.
pub fn reencrypt_all(
    old: &VaultKey,
    new: &VaultKey,
    items: &[(String, Vec<u8>)],
) -> Result<Vec<(String, Vec<u8>)>, VaultError> {
    items
        .iter()
        .map(|(id, sealed)| {
            let aad = id.as_bytes();
            let plaintext = old.open_with_aad(sealed, aad)?;
            Ok((id.clone(), new.seal_with_aad(&plaintext, aad)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{derive_key, SALT_LEN};

    #[test]
    fn long_mixed_passphrase_is_strong() {
        let r = check("Blue-Heron-Kettle-42!");
        assert_eq!(r.strength, Strength::Strong, "{:?}", r.warnings);
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn common_words_are_weak() {
        let r = check("MyPassword2026!!");
        assert_eq!(r.strength, Strength::Weak);
        assert!(r.warnings.iter().any(|w| w.contains("common")));
    }

    #[test]
    fn short_passphrase_is_weak() {
        assert_eq!(check("Tea4Two").strength, Strength::Weak);
    }

    #[test]
    fn repeated_and_sequential_are_weak() {
        assert_eq!(check("aaaaaaaaaaaaaaaaaaaa").strength, Strength::Weak);
        assert_eq!(check("abcdefghijklmnopqrstuvwxyz").strength, Strength::Weak);
    }

    #[test]
    fn medium_length_is_fair() {
        assert_eq!(check("Maple-River-7").strength, Strength::Fair);
    }

    #[test]
    fn passphrase_change_reencrypts_every_item() {
        let salt = [9u8; SALT_LEN];
        let old = derive_key(b"old passphrase here", &salt).unwrap();
        let new_salt = [10u8; SALT_LEN];
        let new = derive_key(b"new passphrase here", &new_salt).unwrap();

        let items: Vec<(String, Vec<u8>)> = [("e1", "wifi: abc"), ("e2", "bank pin 1234")]
            .iter()
            .map(|(id, s)| {
                (
                    id.to_string(),
                    old.seal_with_aad(s.as_bytes(), id.as_bytes()).unwrap(),
                )
            })
            .collect();
        let moved = reencrypt_all(&old, &new, &items).unwrap();
        assert_eq!(moved[0].0, "e1");
        assert_eq!(moved[1].0, "e2");

        // Old key no longer opens the new ciphertext. New key does, with the same id.
        assert!(old.open_with_aad(&moved[0].1, b"e1").is_err());
        assert_eq!(new.open_with_aad(&moved[0].1, b"e1").unwrap(), b"wifi: abc");
        assert_eq!(
            new.open_with_aad(&moved[1].1, b"e2").unwrap(),
            b"bank pin 1234"
        );
    }

    #[test]
    fn reencrypt_refuses_an_item_moved_to_another_id() {
        let salt = [4u8; SALT_LEN];
        let old = derive_key(b"old passphrase here", &salt).unwrap();
        let new = derive_key(b"new passphrase here", &salt).unwrap();
        // The ciphertext was sealed for "e1" but is presented under "e2".
        let items = vec![(
            "e2".to_string(),
            old.seal_with_aad(b"secret", b"e1").unwrap(),
        )];
        assert!(reencrypt_all(&old, &new, &items).is_err());
    }

    #[test]
    fn reencrypt_fails_if_an_item_is_corrupt() {
        let salt = [1u8; SALT_LEN];
        let old = derive_key(b"a", &salt).unwrap();
        let new = derive_key(b"b", &salt).unwrap();
        let items = vec![
            ("e1".to_string(), old.seal_with_aad(b"ok", b"e1").unwrap()),
            ("e2".to_string(), vec![0u8; 40]),
        ];
        assert!(reencrypt_all(&old, &new, &items).is_err());
    }
}
