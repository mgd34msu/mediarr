//! Passwords, tokens and keys.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Bytes from the operating system's source of randomness.
pub fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|error| Error::Internal(format!("no randomness from the system: {error}")))
}

/// A random token of `bytes` bytes, written as lower-case hex.
pub fn token(bytes: usize) -> Result<String> {
    let mut buffer = vec![0u8; bytes];
    random(&mut buffer)?;
    Ok(hex::encode(buffer))
}

/// The SHA-256 of `text`, as lower-case hex: how sessions and API keys are kept, so that the
/// database alone signs nobody in.
pub fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The Argon2id hash of a password, with its own salt, in the PHC string form.
pub fn hash_password(password: &str) -> Result<String> {
    let mut salt = [0u8; 16];
    random(&mut salt)?;
    let salt = SaltString::encode_b64(&salt).map_err(|error| Error::Internal(error.to_string()))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| Error::Internal(format!("the password could not be hashed: {error}")))
}

/// Whether `password` is the one `hash` was made from.
pub fn verify_password(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    }
}

/// Compares two secrets in time that does not depend on where they differ.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A password good enough to keep: 8 to 200 characters.
pub fn check_password(password: &str) -> Result<()> {
    let count = password.chars().count();
    if count < 8 {
        return Err(Error::invalid("a password has at least 8 characters"));
    }
    if count > 200 {
        return Err(Error::invalid("a password has at most 200 characters"));
    }
    Ok(())
}
