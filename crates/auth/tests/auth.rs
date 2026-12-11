//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/users/tests/users.rs`. Requires `DATABASE_URL` to point at a
//! database with migrations applied.

use namphar_vc_core::AppError;
use namphar_vc_database::repositories::SessionRepository;
use namphar_vc_protocol::rest::auth::{LoginRequest, RefreshRequest, RegisterRequest};
use namphar_vc_security::JwtKeys;
use sqlx::PgPool;
use time::Duration;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run auth integration tests");
    namphar_vc_database::create_pool(&url)
        .await
        .expect("connect")
}

fn jwt_keys() -> JwtKeys {
    JwtKeys::from_secret(b"test-secret-key-at-least-this-long").unwrap()
}

fn connections() -> namphar_vc_signaling::ConnectionRegistry {
    namphar_vc_signaling::ConnectionRegistry::new()
}

async fn register_and_login(
    pool: &PgPool,
    label: &str,
) -> namphar_vc_protocol::rest::auth::AuthResponse {
    let suffix = namphar_vc_common::new_id().simple().to_string();
    let username = format!("{label}_{suffix}");
    let email = format!("{label}_{suffix}@example.com");

    namphar_vc_auth::register(
        pool,
        RegisterRequest {
            username: username.clone(),
            email: email.clone(),
            password: "correct horse battery staple".into(),
            display_name: label.into(),
        },
    )
    .await
    .expect("register");

    namphar_vc_auth::login(
        pool,
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        LoginRequest {
            username_or_email: username,
            password: "correct horse battery staple".into(),
            device_name: Some("test-device".into()),
            platform: Some("other".into()),
        },
        None,
        None,
    )
    .await
    .expect("login")
}

#[tokio::test]
async fn replaying_an_already_rotated_refresh_token_revokes_the_session() {
    let pool = pool().await;
    let auth = register_and_login(&pool, "reuse").await;

    // First refresh rotates the token; the original `refresh_token` is now stale.
    let rotated = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: auth.refresh_token.clone(),
        },
    )
    .await
    .expect("first refresh rotates the token");
    assert_ne!(rotated.refresh_token, auth.refresh_token);

    // Replaying the stale (pre-rotation) token is reuse: it must be rejected...
    let replay_result = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: auth.refresh_token.clone(),
        },
    )
    .await;
    assert!(matches!(replay_result, Err(AppError::Unauthorized)));

    // ...and must revoke the session, so even the *current* (legitimately
    // rotated) refresh token stops working afterwards.
    let post_reuse_result = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: rotated.refresh_token.clone(),
        },
    )
    .await;
    assert!(matches!(post_reuse_result, Err(AppError::Unauthorized)));
}

#[tokio::test]
async fn logout_with_all_devices_revokes_every_session_but_not_other_users() {
    let pool = pool().await;
    let alice = register_and_login(&pool, "alice_logout").await;
    let bob = register_and_login(&pool, "bob_logout").await;

    let sessions = SessionRepository::new(&pool);
    let alice_session = sessions
        .find_active_by_refresh_hash(&namphar_vc_security::jwt::hash_refresh_token(
            &alice.refresh_token,
        ))
        .await
        .expect("query")
        .expect("alice session exists");
    let bob_session = sessions
        .find_active_by_refresh_hash(&namphar_vc_security::jwt::hash_refresh_token(
            &bob.refresh_token,
        ))
        .await
        .expect("query")
        .expect("bob session exists");

    namphar_vc_auth::logout(
        &pool,
        &connections(),
        alice_session.user_id,
        alice_session.id,
        true,
    )
    .await
    .expect("logout all devices");

    let alice_refresh_result = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: alice.refresh_token.clone(),
        },
    )
    .await;
    assert!(matches!(alice_refresh_result, Err(AppError::Unauthorized)));

    // Bob's own session is untouched by Alice's all-devices logout.
    let bob_refresh_result = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: bob.refresh_token.clone(),
        },
    )
    .await;
    assert!(bob_refresh_result.is_ok());
    let _ = bob_session;
}

#[tokio::test]
async fn logout_without_all_devices_only_revokes_the_callers_own_session() {
    let pool = pool().await;
    let auth = register_and_login(&pool, "single_logout").await;

    let sessions = SessionRepository::new(&pool);
    let session = sessions
        .find_active_by_refresh_hash(&namphar_vc_security::jwt::hash_refresh_token(
            &auth.refresh_token,
        ))
        .await
        .expect("query")
        .expect("session exists");

    namphar_vc_auth::logout(&pool, &connections(), session.user_id, session.id, false)
        .await
        .expect("logout");

    let refresh_result = namphar_vc_auth::refresh(
        &pool,
        &connections(),
        &jwt_keys(),
        Duration::seconds(900),
        Duration::seconds(2_592_000),
        RefreshRequest {
            refresh_token: auth.refresh_token.clone(),
        },
    )
    .await;
    assert!(matches!(refresh_result, Err(AppError::Unauthorized)));
}

/// Backs the REST `AuthUser` extractor's and the WS handshake's revocation
/// check (`services/api-server/src/extractors.rs`,
/// `services/api-server/src/routes/ws.rs`) — a signature-valid access token
/// must stop authenticating the moment its session is revoked, not only
/// once the token naturally expires.
#[tokio::test]
async fn is_active_reflects_logout() {
    let pool = pool().await;
    let auth = register_and_login(&pool, "is_active").await;

    let sessions = SessionRepository::new(&pool);
    let session = sessions
        .find_active_by_refresh_hash(&namphar_vc_security::jwt::hash_refresh_token(
            &auth.refresh_token,
        ))
        .await
        .expect("query")
        .expect("session exists");

    assert!(sessions.is_active(session.id).await.expect("query"));

    namphar_vc_auth::logout(&pool, &connections(), session.user_id, session.id, false)
        .await
        .expect("logout");

    assert!(!sessions.is_active(session.id).await.expect("query"));
}

/// Logout must force-close any already-open WS connection tied to the
/// revoked session(s), not just block future requests
/// (`docs/security/security-model.md` §3.1).
#[tokio::test]
async fn logout_disconnects_the_sessions_open_ws_connection() {
    let pool = pool().await;
    let auth = register_and_login(&pool, "ws_disconnect").await;
    let claims =
        namphar_vc_security::jwt::verify_access_token(&jwt_keys(), &auth.access_token).unwrap();

    let connections = connections();
    let registered = connections.register(claims.sub, claims.sid).await;
    let shutdown = registered.shutdown.clone();

    let waiter = tokio::spawn(async move {
        tokio::time::timeout(std::time::Duration::from_millis(500), shutdown.notified())
            .await
            .is_ok()
    });
    tokio::task::yield_now().await;

    namphar_vc_auth::logout(&pool, &connections, claims.sub, claims.sid, false)
        .await
        .expect("logout");

    assert!(
        waiter.await.unwrap(),
        "the open connection should have been force-disconnected"
    );
}
