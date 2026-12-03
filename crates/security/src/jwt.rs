use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum JwtError {
    #[error("failed to encode token")]
    Encode,
    #[error("token is invalid or expired")]
    Invalid,
}

/// HMAC-SHA256 signing keys for access tokens. Holding both the encoding and
/// decoding key together keeps call sites from mismatching secrets.
#[derive(Clone)]
pub struct JwtKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl JwtKeys {
    pub fn from_secret(secret: &[u8]) -> Result<Self, JwtError> {
        Ok(Self {
            encoding: EncodingKey::from_secret(secret).map_err(|_| JwtError::Invalid)?,
            decoding: DecodingKey::from_secret(secret).map_err(|_| JwtError::Invalid)?,
        })
    }
}

/// Claims embedded in every short-lived access token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessClaims {
    /// Subject: the authenticated user's id.
    pub sub: Uuid,
    /// The backing session this access token was minted from.
    pub sid: Uuid,
    /// Unique token id, so a specific access token can be revoked by jti.
    pub jti: Uuid,
    pub iat: i64,
    pub exp: i64,
}

pub fn create_access_token(
    keys: &JwtKeys,
    user_id: Uuid,
    session_id: Uuid,
    ttl: Duration,
) -> Result<(String, Uuid), JwtError> {
    let now = OffsetDateTime::now_utc();
    let jti = Uuid::new_v4();
    let claims = AccessClaims {
        sub: user_id,
        sid: session_id,
        jti,
        iat: now.unix_timestamp(),
        exp: (now + ttl).unix_timestamp(),
    };
    let token =
        encode(&Header::default(), &claims, &keys.encoding).map_err(|_| JwtError::Encode)?;
    Ok((token, jti))
}

pub fn verify_access_token(keys: &JwtKeys, token: &str) -> Result<AccessClaims, JwtError> {
    let data = decode::<AccessClaims>(token, &keys.decoding, &Validation::default())
        .map_err(|_| JwtError::Invalid)?;
    Ok(data.claims)
}

/// An opaque refresh token. Only `hash` is persisted (in `user_sessions`);
/// `plaintext` is returned to the client once and never stored.
pub struct RefreshTokenPair {
    pub plaintext: String,
    pub hash: String,
}

/// Generates a new high-entropy refresh token (256 bits of randomness,
/// base64url-encoded) and its SHA-256 hash for storage.
///
/// A slow KDF (Argon2) is deliberately not used here: unlike user passwords,
/// refresh tokens already have 256 bits of entropy, so a fast, collision
/// resistant hash is sufficient and keeps refresh-token lookups cheap.
pub fn generate_refresh_token() -> RefreshTokenPair {
    use base64::Engine;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let plaintext = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let hash = hash_refresh_token(&plaintext);
    RefreshTokenPair { plaintext, hash }
}

pub fn hash_refresh_token(plaintext: &str) -> String {
    let digest = Sha256::digest(plaintext.as_bytes());
    hex::encode(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_token_roundtrip() {
        let keys = JwtKeys::from_secret(b"test-secret-key-at-least-this-long").unwrap();
        let user_id = Uuid::new_v4();
        let session_id = Uuid::new_v4();
        let (token, jti) =
            create_access_token(&keys, user_id, session_id, Duration::minutes(15)).unwrap();
        let claims = verify_access_token(&keys, &token).unwrap();
        assert_eq!(claims.sub, user_id);
        assert_eq!(claims.sid, session_id);
        assert_eq!(claims.jti, jti);
    }

    #[test]
    fn expired_token_is_rejected() {
        let keys = JwtKeys::from_secret(b"test-secret-key-at-least-this-long").unwrap();
        // jsonwebtoken applies a default 60s leeway around `exp`, so go well past it.
        let (token, _) =
            create_access_token(&keys, Uuid::new_v4(), Uuid::new_v4(), Duration::minutes(-5))
                .unwrap();
        assert!(verify_access_token(&keys, &token).is_err());
    }

    #[test]
    fn refresh_token_hash_is_deterministic() {
        let pair = generate_refresh_token();
        assert_eq!(hash_refresh_token(&pair.plaintext), pair.hash);
    }
}
