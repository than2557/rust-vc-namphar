use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("password hashing failed")]
    HashFailed,
    #[error("stored password hash is malformed")]
    MalformedHash,
    #[error("password does not match")]
    Mismatch,
}

/// Hashes a plaintext password with Argon2id using a fresh random salt.
/// The returned string is a self-describing PHC hash (algorithm, params and
/// salt are embedded), so verification never needs out-of-band parameters.
pub fn hash_password(plaintext: &str) -> Result<String, PasswordError> {
    let argon2 = Argon2::default();
    argon2
        .hash_password(plaintext.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| PasswordError::HashFailed)
}

/// Verifies a plaintext password against a previously stored PHC hash string.
pub fn verify_password(plaintext: &str, stored_hash: &str) -> Result<(), PasswordError> {
    let parsed_hash = PasswordHash::new(stored_hash).map_err(|_| PasswordError::MalformedHash)?;
    Argon2::default()
        .verify_password(plaintext.as_bytes(), &parsed_hash)
        .map_err(|_| PasswordError::Mismatch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify_roundtrip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password("correct horse battery staple", &hash).is_ok());
        assert!(verify_password("wrong password", &hash).is_err());
    }

    #[test]
    fn distinct_hashes_for_same_password() {
        let a = hash_password("same-password").unwrap();
        let b = hash_password("same-password").unwrap();
        assert_ne!(a, b, "salts must be randomized per hash");
    }
}
