//! AES-256-GCM implementation of the [`SecretCipher`] port, with key rotation.
//!
//! Stored format of a ciphertext: `version (1 byte) || nonce (12 bytes) || ciphertext || tag`.
//! The ID of the key that encrypted it is stored next to it (`credential_key_id`), so old values
//! stay readable after the key is rotated: the new key encrypts, previous keys only decrypt.
//! The [`SecretContext`] is authenticated as associated data.

use std::collections::HashMap;

use aes_gcm::aead::{Aead, AeadCore, OsRng, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use ah_application::secrets::{CipherError, EncryptedSecret, SecretCipher, SecretContext};
use secrecy::{ExposeSecret, SecretString};

use crate::config::EncryptionSettings;

/// Version byte of the ciphertext format.
const FORMAT_VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// AES-256-GCM cipher holding the current key and the previous keys kept for decryption.
pub struct AesGcmCipher {
    current: Option<String>,
    keys: HashMap<String, Aes256Gcm>,
}

impl AesGcmCipher {
    /// Builds the cipher from validated settings. Without a configured key, every operation
    /// returns [`CipherError::NotConfigured`].
    pub fn new(settings: &EncryptionSettings) -> Self {
        let mut keys = HashMap::new();
        let mut current = None;
        if let Some(key) = &settings.current {
            keys.insert(
                key.id.clone(),
                Aes256Gcm::new(key.bytes.expose_secret().into()),
            );
            current = Some(key.id.clone());
        }
        for key in &settings.previous {
            keys.insert(
                key.id.clone(),
                Aes256Gcm::new(key.bytes.expose_secret().into()),
            );
        }
        Self { current, keys }
    }

    /// `true` if a key is configured for encryption.
    pub fn is_configured(&self) -> bool {
        self.current.is_some()
    }
}

impl std::fmt::Debug for AesGcmCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut key_ids: Vec<&String> = self.keys.keys().collect();
        key_ids.sort();
        f.debug_struct("AesGcmCipher")
            .field("current", &self.current)
            .field("key_ids", &key_ids)
            .finish()
    }
}

impl SecretCipher for AesGcmCipher {
    fn encrypt(
        &self,
        secret: &SecretString,
        context: &SecretContext,
    ) -> Result<EncryptedSecret, CipherError> {
        let key_id = self.current.as_ref().ok_or(CipherError::NotConfigured)?;
        let cipher = self.keys.get(key_id).ok_or(CipherError::NotConfigured)?;

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let sealed = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: secret.expose_secret().as_bytes(),
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| CipherError::Encryption)?;

        let mut ciphertext = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        ciphertext.push(FORMAT_VERSION);
        ciphertext.extend_from_slice(&nonce);
        ciphertext.extend_from_slice(&sealed);
        Ok(EncryptedSecret {
            key_id: key_id.clone(),
            ciphertext,
        })
    }

    fn decrypt(
        &self,
        encrypted: &EncryptedSecret,
        context: &SecretContext,
    ) -> Result<SecretString, CipherError> {
        if self.keys.is_empty() {
            return Err(CipherError::NotConfigured);
        }
        let cipher = self
            .keys
            .get(&encrypted.key_id)
            .ok_or_else(|| CipherError::UnknownKey(encrypted.key_id.clone()))?;

        let data = &encrypted.ciphertext;
        if data.len() < 1 + NONCE_LEN + TAG_LEN || data[0] != FORMAT_VERSION {
            return Err(CipherError::Decryption);
        }
        let nonce = Nonce::from_slice(&data[1..=NONCE_LEN]);
        let plaintext = cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &data[1 + NONCE_LEN..],
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| CipherError::Decryption)?;
        let text = String::from_utf8(plaintext).map_err(|_| CipherError::Decryption)?;
        Ok(SecretString::from(text))
    }
}

#[cfg(test)]
mod tests {
    use ah_application::domain::GamingAccountId;
    use secrecy::SecretBox;

    use super::*;
    use crate::config::EncryptionKey;

    fn key(id: &str, byte: u8) -> EncryptionKey {
        EncryptionKey {
            id: id.to_owned(),
            bytes: SecretBox::new(Box::new([byte; 32])),
        }
    }

    fn cipher(current: Option<EncryptionKey>, previous: Vec<EncryptionKey>) -> AesGcmCipher {
        AesGcmCipher::new(&EncryptionSettings { current, previous })
    }

    fn secret(value: &str) -> SecretString {
        SecretString::from(value.to_owned())
    }

    #[test]
    fn round_trips_and_hides_the_plaintext() {
        let cipher = cipher(Some(key("k1", 7)), vec![]);
        let context = SecretContext::gaming_account(GamingAccountId::new());

        let encrypted = cipher.encrypt(&secret("ra-api-key-123"), &context).unwrap();

        assert_eq!(encrypted.key_id, "k1");
        assert_eq!(encrypted.ciphertext[0], FORMAT_VERSION);
        assert!(
            !encrypted
                .ciphertext
                .windows(b"ra-api-key-123".len())
                .any(|window| window == b"ra-api-key-123")
        );
        let decrypted = cipher.decrypt(&encrypted, &context).unwrap();
        assert_eq!(decrypted.expose_secret(), "ra-api-key-123");
    }

    #[test]
    fn uses_a_fresh_nonce_every_time() {
        let cipher = cipher(Some(key("k1", 7)), vec![]);
        let context = SecretContext::gaming_account(GamingAccountId::new());
        let first = cipher.encrypt(&secret("same"), &context).unwrap();
        let second = cipher.encrypt(&secret("same"), &context).unwrap();
        assert_ne!(first.ciphertext, second.ciphertext);
    }

    #[test]
    fn a_ciphertext_cannot_be_moved_to_another_account() {
        let cipher = cipher(Some(key("k1", 7)), vec![]);
        let encrypted = cipher
            .encrypt(
                &secret("token"),
                &SecretContext::gaming_account(GamingAccountId::new()),
            )
            .unwrap();
        let other_account = SecretContext::gaming_account(GamingAccountId::new());
        assert_eq!(
            cipher.decrypt(&encrypted, &other_account).unwrap_err(),
            CipherError::Decryption
        );
    }

    #[test]
    fn detects_tampering_and_malformed_data() {
        let cipher = cipher(Some(key("k1", 7)), vec![]);
        let context = SecretContext::gaming_account(GamingAccountId::new());
        let encrypted = cipher.encrypt(&secret("token"), &context).unwrap();

        let mut tampered = encrypted.clone();
        let last = tampered.ciphertext.len() - 1;
        tampered.ciphertext[last] ^= 0x01;
        assert_eq!(
            cipher.decrypt(&tampered, &context).unwrap_err(),
            CipherError::Decryption
        );

        let mut wrong_version = encrypted.clone();
        wrong_version.ciphertext[0] = 9;
        assert_eq!(
            cipher.decrypt(&wrong_version, &context).unwrap_err(),
            CipherError::Decryption
        );

        let truncated = EncryptedSecret {
            key_id: "k1".into(),
            ciphertext: vec![FORMAT_VERSION, 1, 2, 3],
        };
        assert_eq!(
            cipher.decrypt(&truncated, &context).unwrap_err(),
            CipherError::Decryption
        );
    }

    #[test]
    fn rotation_keeps_old_secrets_readable() {
        let context = SecretContext::gaming_account(GamingAccountId::new());
        let before = cipher(Some(key("k1", 7)), vec![]);
        let old = before.encrypt(&secret("legacy"), &context).unwrap();

        let after = cipher(Some(key("k2", 9)), vec![key("k1", 7)]);
        assert_eq!(
            after.decrypt(&old, &context).unwrap().expose_secret(),
            "legacy"
        );
        assert_eq!(
            after.encrypt(&secret("new"), &context).unwrap().key_id,
            "k2"
        );

        let without_old_key = cipher(Some(key("k2", 9)), vec![]);
        assert_eq!(
            without_old_key.decrypt(&old, &context).unwrap_err(),
            CipherError::UnknownKey("k1".into())
        );
    }

    #[test]
    fn refuses_to_work_without_a_key() {
        let cipher = cipher(None, vec![]);
        let context = SecretContext::gaming_account(GamingAccountId::new());
        assert!(!cipher.is_configured());
        assert_eq!(
            cipher.encrypt(&secret("x"), &context).unwrap_err(),
            CipherError::NotConfigured
        );
    }

    #[test]
    fn debug_output_lists_key_ids_only() {
        let cipher = cipher(Some(key("k2", 9)), vec![key("k1", 7)]);
        assert_eq!(
            format!("{cipher:?}"),
            r#"AesGcmCipher { current: Some("k2"), key_ids: ["k1", "k2"] }"#
        );
    }
}
