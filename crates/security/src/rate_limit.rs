//! In-process rate limiting (`docs/security/security-model.md` §5) applied
//! at two granularities — per-IP for unauthenticated endpoints, per-account
//! for authenticated ones — each a separate named [`RateLimit`] keyed by an
//! arbitrary caller-chosen string.
//!
//! Backed by an in-memory `governor` limiter per process: adequate for a
//! single-instance Mode A (self-hosted) deployment. A multi-instance Mode B
//! deployment would need a shared backend (Redis) to enforce limits
//! consistently across instances — `crates/config::redis_url` is read but
//! not yet wired to anything, so that's a known limitation, not an oversight.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use governor::clock::{Clock, DefaultClock};
use governor::state::keyed::DefaultKeyedStateStore;
use governor::{Quota, RateLimiter as GovernorLimiter};

type KeyedLimiter = GovernorLimiter<String, DefaultKeyedStateStore<String>, DefaultClock>;

/// A single named quota, keyed by whatever the call site wants to bound —
/// an IP address, a user id, an attempted username/email.
#[derive(Clone)]
pub struct RateLimit {
    limiter: Arc<KeyedLimiter>,
    clock: DefaultClock,
}

impl RateLimit {
    pub fn per_second(count: u32) -> Self {
        Self::new(Quota::per_second(
            NonZeroU32::new(count).expect("count must be > 0"),
        ))
    }

    pub fn per_minute(count: u32) -> Self {
        Self::new(Quota::per_minute(
            NonZeroU32::new(count).expect("count must be > 0"),
        ))
    }

    pub fn per_hour(count: u32) -> Self {
        Self::new(Quota::per_hour(
            NonZeroU32::new(count).expect("count must be > 0"),
        ))
    }

    fn new(quota: Quota) -> Self {
        Self {
            limiter: Arc::new(GovernorLimiter::keyed(quota)),
            clock: DefaultClock::default(),
        }
    }

    /// `Ok(())` when `key` is still within quota; `Err(retry_after)` with how
    /// long the caller should wait otherwise (surfaced as a `Retry-After`
    /// hint on the resulting `429`, `docs/api/rest-api.md`).
    pub fn check(&self, key: &str) -> Result<(), Duration> {
        self.limiter
            .check_key(&key.to_string())
            .map_err(|not_until| not_until.wait_time_from(self.clock.now()))
    }
}

/// All rate limits enforced by the API server, grouped so `AppState` can
/// hold exactly one `Arc` of them. Quotas are deliberately generous enough
/// not to bother a legitimate client under normal use, while still bounding
/// credential-stuffing, registration abuse, and authenticated-endpoint spam.
#[derive(Clone)]
pub struct RateLimiters {
    /// `POST /auth/register`, keyed by source IP.
    pub register_per_ip: RateLimit,
    /// `POST /auth/login`, keyed by source IP.
    pub login_per_ip: RateLimit,
    /// `POST /auth/login`, keyed by the attempted `username_or_email` —
    /// blunts credential-stuffing against one account even when distributed
    /// across many source IPs.
    pub login_per_account: RateLimit,
    /// `POST /conversations/{id}/messages`, keyed by sender `user_id`.
    pub message_send_per_account: RateLimit,
    /// `POST /voice/calls`, keyed by caller `user_id`.
    pub call_initiation_per_account: RateLimit,
    /// `POST /voice/channels/{id}/token`, keyed by `user_id`.
    pub channel_token_mint_per_account: RateLimit,
}

impl Default for RateLimiters {
    fn default() -> Self {
        Self {
            register_per_ip: RateLimit::per_hour(5),
            login_per_ip: RateLimit::per_minute(20),
            login_per_account: RateLimit::per_minute(10),
            message_send_per_account: RateLimit::per_second(10),
            call_initiation_per_account: RateLimit::per_minute(5),
            channel_token_mint_per_account: RateLimit::per_minute(20),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_the_burst_then_rejects() {
        let limit = RateLimit::per_minute(2);
        assert!(limit.check("alice").is_ok());
        assert!(limit.check("alice").is_ok());
        assert!(limit.check("alice").is_err());
    }

    #[test]
    fn different_keys_have_independent_quotas() {
        let limit = RateLimit::per_minute(1);
        assert!(limit.check("alice").is_ok());
        assert!(limit.check("bob").is_ok());
        assert!(limit.check("alice").is_err());
        assert!(limit.check("bob").is_err());
    }
}
