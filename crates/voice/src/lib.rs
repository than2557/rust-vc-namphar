//! Voice business logic.
//!
//! **Phase 3 (this crate's current scope):** 1:1 call lifecycle
//! (`place_call`/`accept_call`/`reject_call`/`end_call`), WebRTC signaling
//! relay authorization (`relay_target`), and time-limited TURN credential
//! minting (`mint_ice_servers`) — see
//! `docs/architecture/voice-architecture.md` §1. Mirrors the shape of
//! `crates/messaging`: pure business logic, no HTTP/WS knowledge;
//! `services/api-server` maps these onto `/api/v1/voice/*` and fans out the
//! resulting WS events via `crates/signaling`.
//!
//! **Phase 4 (not yet implemented):** group voice rooms via a LiveKit-backed
//! `SfuAdapter` (below) — see `docs/roadmap.md`.

use hmac::{Hmac, KeyInit, Mac};
use namphar_vc_common::Id;
use namphar_vc_config::AppConfig;
use namphar_vc_core::AppError;
use namphar_vc_database::repositories::{CallRepository, UserRepository};
use namphar_vc_protocol::rest::voice::{CallDto, IceServerDto, IceServersResponse};
use sha1::Sha1;
use sqlx::PgPool;
use time::OffsetDateTime;

/// Places a 1:1 call from `caller_id` to `callee_id`. Rejects a self-call,
/// an unknown callee, or either party already being on an active call
/// (`docs/api/rest-api.md` §Voice: `422 already_in_call`).
pub async fn place_call(pool: &PgPool, caller_id: Id, callee_id: Id) -> Result<CallDto, AppError> {
    if caller_id == callee_id {
        return Err(AppError::Validation("cannot call yourself".into()));
    }

    UserRepository::new(pool)
        .find_by_id(callee_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let calls = CallRepository::new(pool);
    if calls.has_active_call(caller_id).await? || calls.has_active_call(callee_id).await? {
        return Err(AppError::UnprocessableEntity(
            "already_in_call",
            "one of the parties is already on an active call".into(),
        ));
    }

    let call = calls
        .create(namphar_vc_common::new_id(), caller_id, callee_id)
        .await?;
    Ok(to_call_dto(call))
}

/// Accepts a `ringing` call. Only the callee may accept.
pub async fn accept_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<CallDto, AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let accepted = calls
        .accept(call_id)
        .await?
        .ok_or_else(|| AppError::Conflict("call is no longer ringing".into()))?;
    Ok(to_call_dto(accepted))
}

/// Rejects a `ringing` call. Only the callee may reject.
pub async fn reject_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<CallDto, AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let rejected = calls
        .reject(call_id)
        .await?
        .ok_or_else(|| AppError::Conflict("call is no longer ringing".into()))?;
    Ok(to_call_dto(rejected))
}

/// Ends a `ringing` (→ `missed`) or `accepted` (→ `ended`) call. Either
/// party may end it. Returns the call plus the *other* participant's id, so
/// the REST layer knows who to notify over WebSocket.
pub async fn end_call(pool: &PgPool, call_id: Id, user_id: Id) -> Result<(CallDto, Id), AppError> {
    let calls = CallRepository::new(pool);
    let call = calls.find_by_id(call_id).await?.ok_or(AppError::NotFound)?;
    if call.caller_id != user_id && call.callee_id != user_id {
        return Err(AppError::Forbidden);
    }

    let new_status = if call.status == "ringing" {
        "missed"
    } else {
        "ended"
    };
    let ended = calls
        .end(call_id, new_status)
        .await?
        .ok_or_else(|| AppError::Conflict("call has already ended".into()))?;

    let other = if user_id == ended.caller_id {
        ended.callee_id
    } else {
        ended.caller_id
    };
    Ok((to_call_dto(ended), other))
}

/// Authorizes an inbound `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate`
/// frame and resolves its relay target: `sender_id` must be a party to
/// `call_id`, and the call must currently be `accepted` (signaling happens
/// only after both sides have confirmed the call, per the sequence in
/// `docs/architecture/voice-architecture.md` §1.3) — returns the *other*
/// participant's id to relay to, or `None` if unauthorized/not relayable.
pub async fn relay_target(pool: &PgPool, call_id: Id, sender_id: Id) -> Option<Id> {
    let call = CallRepository::new(pool).find_by_id(call_id).await.ok()??;
    if call.status != "accepted" {
        return None;
    }
    if call.caller_id == sender_id {
        Some(call.callee_id)
    } else if call.callee_id == sender_id {
        Some(call.caller_id)
    } else {
        None
    }
}

/// Mints time-limited TURN credentials using Coturn's `use-auth-secret` REST
/// API scheme (`username = "{expiry_unix_ts}:{user_id}"`,
/// `credential = base64(HMAC-SHA1(secret, username))`), alongside a plain
/// STUN entry. Returns STUN-only when no `TURN_STATIC_AUTH_SECRET` is
/// configured (dev fallback — direct/flat-network calls still work without
/// Coturn).
pub fn mint_ice_servers(config: &AppConfig, user_id: Id) -> IceServersResponse {
    let ttl = config.turn_credential_ttl_seconds;
    let host = &config.turn_public_host;
    let mut ice_servers = vec![IceServerDto {
        urls: vec![format!("stun:{host}:{}", config.turn_listen_port)],
        username: None,
        credential: None,
    }];

    if let Some(secret) = &config.turn_static_auth_secret {
        let expiry = OffsetDateTime::now_utc().unix_timestamp() + ttl;
        let username = format!("{expiry}:{user_id}");
        let credential = sign_turn_username(secret, &username);

        let mut urls = vec![
            format!("turn:{host}:{}?transport=udp", config.turn_listen_port),
            format!("turn:{host}:{}?transport=tcp", config.turn_listen_port),
        ];
        if let Some(tls_port) = config.turn_tls_port {
            urls.push(format!("turns:{host}:{tls_port}?transport=tcp"));
        }

        ice_servers.push(IceServerDto {
            urls,
            username: Some(username),
            credential: Some(credential),
        });
    }

    IceServersResponse {
        ice_servers,
        ttl_seconds: ttl,
    }
}

fn sign_turn_username(secret: &str, username: &str) -> String {
    use base64::Engine;
    let mut mac =
        Hmac::<Sha1>::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any length");
    mac.update(username.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

fn to_call_dto(call: namphar_vc_database::models::Call) -> CallDto {
    CallDto {
        id: call.id,
        caller_id: call.caller_id,
        callee_id: call.callee_id,
        status: call.status,
        accepted_at: call.started_at,
        ended_at: call.ended_at,
        created_at: call.created_at,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("group voice is not yet implemented (Phase 4)")]
    NotImplemented,
}

/// Adapter boundary for the SFU backing group voice rooms, so LiveKit can be
/// swapped for another SFU later without touching call sites. No
/// implementation yet - see module docs.
pub trait SfuAdapter {
    type Error;

    fn mint_room_token(&self, room_name: &str, identity: &str) -> Result<String, Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_signature_is_deterministic_for_the_same_username() {
        let a = sign_turn_username("secret", "1234:user");
        let b = sign_turn_username("secret", "1234:user");
        assert_eq!(a, b);
    }

    #[test]
    fn turn_signature_differs_for_different_usernames() {
        let a = sign_turn_username("secret", "1234:user-a");
        let b = sign_turn_username("secret", "1234:user-b");
        assert_ne!(a, b);
    }

    #[test]
    fn mint_ice_servers_is_stun_only_without_a_configured_secret() {
        let config = test_config(None);
        let user_id = namphar_vc_common::new_id();
        let response = mint_ice_servers(&config, user_id);
        assert_eq!(response.ice_servers.len(), 1);
        assert!(response.ice_servers[0].urls[0].starts_with("stun:"));
    }

    #[test]
    fn mint_ice_servers_includes_turn_and_turns_when_secret_is_configured() {
        let config = test_config(Some("shh".to_string()));
        let user_id = namphar_vc_common::new_id();
        let response = mint_ice_servers(&config, user_id);
        assert_eq!(response.ice_servers.len(), 2);
        let turn = &response.ice_servers[1];
        assert!(
            turn.username
                .as_deref()
                .unwrap()
                .ends_with(&user_id.to_string())
        );
        assert!(turn.urls.iter().any(|u| u.starts_with("turn:")));
        assert!(turn.urls.iter().any(|u| u.starts_with("turns:")));
    }

    fn test_config(turn_static_auth_secret: Option<String>) -> AppConfig {
        AppConfig {
            bind_address: "0.0.0.0:8080".into(),
            database_url: "postgres://localhost/test".into(),
            redis_url: None,
            jwt_secret: "test".into(),
            access_token_ttl_seconds: 900,
            refresh_token_ttl_seconds: 2_592_000,
            livekit_url: None,
            livekit_api_key: None,
            livekit_api_secret: None,
            cors_allowed_origins: vec![],
            turn_realm: "namphar-vc.local".into(),
            turn_static_auth_secret,
            turn_public_host: "localhost".into(),
            turn_listen_port: 3478,
            turn_tls_port: Some(5349),
            turn_credential_ttl_seconds: 3600,
        }
    }
}
