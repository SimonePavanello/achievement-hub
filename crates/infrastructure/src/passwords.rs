//! Argon2id password hashing and session tokens.

use ah_application::auth::{AuthError, PasswordHasher, SessionTokens};
use argon2::password_hash::{PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher as _, PasswordVerifier};
use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand_core::{OsRng, RngCore};
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};

fn hash_blocking(password: &[u8]) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
    // Argon2id, version 19, m = 19 MiB, t = 2, p = 1: the OWASP recommendation.
    Ok(Argon2::default()
        .hash_password(password, &salt)?
        .to_string())
}

fn verify_blocking(password: &[u8], hash: &str) -> bool {
    PasswordHash::new(hash)
        .and_then(|parsed| Argon2::default().verify_password(password, &parsed))
        .is_ok()
}

/// Argon2id [`PasswordHasher`]. Hashing runs on the blocking thread pool, so it never stalls
/// the async runtime.
pub struct Argon2Hasher {
    /// Hash of a random password, verified when the email is unknown (equal timing).
    dummy_hash: String,
}

impl Argon2Hasher {
    /// Creates the hasher. Computes one dummy hash, which takes a fraction of a second.
    pub fn new() -> Self {
        let mut random = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *random);
        let dummy_hash = hash_blocking(&*random).expect("hashing random bytes cannot fail");
        Self { dummy_hash }
    }
}

impl Default for Argon2Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Argon2Hasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Argon2Hasher")
    }
}

#[async_trait]
impl PasswordHasher for Argon2Hasher {
    async fn hash(&self, password: &SecretString) -> Result<String, AuthError> {
        let password = Zeroizing::new(password.expose_secret().as_bytes().to_vec());
        tokio::task::spawn_blocking(move || hash_blocking(&password))
            .await
            .map_err(|_| AuthError::Hashing)?
            .map_err(|_| AuthError::Hashing)
    }

    async fn verify(&self, password: &SecretString, hash: Option<&str>) -> bool {
        let password = Zeroizing::new(password.expose_secret().as_bytes().to_vec());
        let hash = hash.unwrap_or(&self.dummy_hash).to_owned();
        tokio::task::spawn_blocking(move || verify_blocking(&password, &hash))
            .await
            .unwrap_or(false)
    }
}

/// 256-bit random session tokens, stored as their SHA-256 hash.
#[derive(Debug, Default, Clone, Copy)]
pub struct RandomSessionTokens;

impl SessionTokens for RandomSessionTokens {
    fn generate(&self) -> (SecretString, Vec<u8>) {
        let mut bytes = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *bytes);
        let token = URL_SAFE_NO_PAD.encode(bytes.as_slice());
        let hash = self.hash(&token);
        (SecretString::from(token), hash)
    }

    fn hash(&self, token: &str) -> Vec<u8> {
        Sha256::digest(token.as_bytes()).to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(value: &str) -> SecretString {
        SecretString::from(value.to_owned())
    }

    #[tokio::test]
    async fn hashes_with_argon2id_and_verifies() {
        let hasher = Argon2Hasher::new();
        let hash = hasher.hash(&secret("correct horse battery")).await.unwrap();
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{hash}"
        );
        assert!(!hash.contains("correct horse"));
        assert!(
            hasher
                .verify(&secret("correct horse battery"), Some(&hash))
                .await
        );
        assert!(!hasher.verify(&secret("wrong password"), Some(&hash)).await);
    }

    #[tokio::test]
    async fn salts_every_hash() {
        let hasher = Argon2Hasher::new();
        let first = hasher.hash(&secret("same password!")).await.unwrap();
        let second = hasher.hash(&secret("same password!")).await.unwrap();
        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn unknown_users_and_malformed_hashes_never_verify() {
        let hasher = Argon2Hasher::new();
        assert!(!hasher.verify(&secret("anything at all"), None).await);
        assert!(
            !hasher
                .verify(&secret("anything at all"), Some("not a hash"))
                .await
        );
    }

    #[test]
    fn tokens_are_random_and_only_their_hash_is_kept() {
        let tokens = RandomSessionTokens;
        let (first, first_hash) = tokens.generate();
        let (second, _) = tokens.generate();
        assert_ne!(first.expose_secret(), second.expose_secret());
        assert_eq!(first.expose_secret().len(), 43, "256 bits in base64url");
        assert_eq!(first_hash.len(), 32);
        assert_eq!(tokens.hash(first.expose_secret()), first_hash);
    }
}
