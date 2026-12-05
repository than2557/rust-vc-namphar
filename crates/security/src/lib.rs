//! Password hashing and JWT access/refresh token handling.
//!
//! No custom cryptographic primitives are implemented here: password hashing
//! delegates to `argon2` (Argon2id) and tokens are signed JWTs via
//! `jsonwebtoken` (HMAC-SHA256). Both are mature, audited crates.

pub mod jwt;
pub mod password;
pub mod rate_limit;

pub use jwt::{AccessClaims, JwtKeys, RefreshTokenPair};
pub use password::{PasswordError, hash_password, verify_password};
pub use rate_limit::{RateLimit, RateLimiters};

#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error("password error: {0}")]
    Password(#[from] PasswordError),
    #[error("token error: {0}")]
    Token(#[from] jwt::JwtError),
}
