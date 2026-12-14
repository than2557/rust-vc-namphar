//! Integration tests against a real PostgreSQL instance. Requires
//! `DATABASE_URL` to point at a database with the migrations applied, e.g.:
//!
//! ```powershell
//! docker run --rm -d -p 5555:5432 -e POSTGRES_USER=rusttalk -e POSTGRES_PASSWORD=devpass -e POSTGRES_DB=rusttalk postgres:16-alpine
//! $env:DATABASE_URL = "postgres://rusttalk:devpass@localhost:5555/rusttalk"
//! sqlx migrate run --source migrations
//! cargo test -p namphar-vc-database --test repositories
//! ```

use namphar_vc_database::repositories::{
    DeviceRepository, ServerRepository, SessionRepository, UserRepository, VoiceChannelRepository,
};
use time::{Duration, OffsetDateTime};

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run database integration tests");
    namphar_vc_database::create_pool(&url)
        .await
        .expect("connect")
}

#[tokio::test]
async fn user_register_and_lookup_roundtrip() {
    let pool = pool().await;
    let repo = UserRepository::new(&pool);

    let id = namphar_vc_common::new_id();
    let suffix = id.simple().to_string();
    let username = format!("tester_{suffix}");
    let email = format!("tester_{suffix}@example.com");

    let created = repo
        .create(
            id,
            &username,
            &email,
            "argon2-hash-placeholder",
            "Test User",
        )
        .await
        .expect("create user");
    assert_eq!(created.username, username);

    let by_username = repo
        .find_by_username_or_email(&username)
        .await
        .expect("query")
        .expect("found by username");
    assert_eq!(by_username.id, id);

    let by_email = repo
        .find_by_username_or_email(&email)
        .await
        .expect("query")
        .expect("found by email");
    assert_eq!(by_email.id, id);

    let by_id = repo
        .find_by_id(id)
        .await
        .expect("query")
        .expect("found by id");
    assert_eq!(by_id.email, email);
}

#[tokio::test]
async fn duplicate_username_is_rejected_by_unique_index() {
    let pool = pool().await;
    let repo = UserRepository::new(&pool);

    let suffix = namphar_vc_common::new_id().simple().to_string();
    let username = format!("dup_{suffix}");

    repo.create(
        namphar_vc_common::new_id(),
        &username,
        &format!("{username}@example.com"),
        "hash",
        "First",
    )
    .await
    .expect("first insert succeeds");

    let second = repo
        .create(
            namphar_vc_common::new_id(),
            &username,
            &format!("{username}-2@example.com"),
            "hash",
            "Second",
        )
        .await;

    assert!(
        second.is_err(),
        "second insert with same username must fail"
    );
}

#[tokio::test]
async fn device_find_or_create_is_idempotent() {
    let pool = pool().await;
    let users = UserRepository::new(&pool);
    let devices = DeviceRepository::new(&pool);

    let suffix = namphar_vc_common::new_id().simple().to_string();
    let user = users
        .create(
            namphar_vc_common::new_id(),
            &format!("device_owner_{suffix}"),
            &format!("device_owner_{suffix}@example.com"),
            "hash",
            "Device Owner",
        )
        .await
        .expect("create user");

    let first = devices
        .find_or_create(namphar_vc_common::new_id(), user.id, "My Laptop", "windows")
        .await
        .expect("create device");

    let second = devices
        .find_or_create(namphar_vc_common::new_id(), user.id, "My Laptop", "windows")
        .await
        .expect("find existing device");

    assert_eq!(
        first.id, second.id,
        "same user+name+platform must reuse the device row"
    );
}

#[tokio::test]
async fn session_lifecycle_create_rotate_revoke() {
    let pool = pool().await;
    let users = UserRepository::new(&pool);
    let sessions = SessionRepository::new(&pool);

    let suffix = namphar_vc_common::new_id().simple().to_string();
    let user = users
        .create(
            namphar_vc_common::new_id(),
            &format!("session_user_{suffix}"),
            &format!("session_user_{suffix}@example.com"),
            "hash",
            "Session User",
        )
        .await
        .expect("create user");

    let session_id = namphar_vc_common::new_id();
    let expires_at = OffsetDateTime::now_utc() + Duration::days(30);
    let hash_v1 = format!("refresh-hash-v1-{suffix}");
    let hash_v2 = format!("refresh-hash-v2-{suffix}");
    let created = sessions
        .create(
            session_id,
            user.id,
            None,
            &hash_v1,
            namphar_vc_common::new_id(),
            Some("integration-test"),
            Some("127.0.0.1"),
            expires_at,
        )
        .await
        .expect("create session");
    assert_eq!(created.id, session_id);

    let found = sessions
        .find_active_by_refresh_hash(&hash_v1)
        .await
        .expect("query")
        .expect("active session found");
    assert_eq!(found.id, session_id);

    let rotated = sessions
        .rotate(
            session_id,
            &hash_v2,
            namphar_vc_common::new_id(),
            OffsetDateTime::now_utc() + Duration::days(30),
        )
        .await
        .expect("rotate session");
    assert_eq!(rotated.refresh_token_hash, hash_v2);

    let old_hash_gone = sessions
        .find_active_by_refresh_hash(&hash_v1)
        .await
        .expect("query");
    assert!(
        old_hash_gone.is_none(),
        "old refresh token must no longer be active"
    );

    sessions.revoke(session_id).await.expect("revoke session");

    let after_revoke = sessions
        .find_active_by_refresh_hash(&hash_v2)
        .await
        .expect("query");
    assert!(
        after_revoke.is_none(),
        "revoked session must not be returned as active"
    );
}

#[tokio::test]
async fn server_delete_cascades_to_its_channels() {
    let pool = pool().await;
    let users = UserRepository::new(&pool);
    let servers = ServerRepository::new(&pool);
    let channels = VoiceChannelRepository::new(&pool);

    let suffix = namphar_vc_common::new_id().simple().to_string();
    let owner = users
        .create(
            namphar_vc_common::new_id(),
            &format!("server_owner_{suffix}"),
            &format!("server_owner_{suffix}@example.com"),
            "hash",
            "Server Owner",
        )
        .await
        .expect("create user");

    let server = servers
        .create(namphar_vc_common::new_id(), "Test Server", owner.id)
        .await
        .expect("create server");

    let channel = channels
        .create(
            namphar_vc_common::new_id(),
            server.id,
            "general",
            &format!("sfu-room-{suffix}"),
            owner.id,
        )
        .await
        .expect("create channel");

    let deleted = servers.delete(server.id).await.expect("delete server");
    assert!(deleted, "delete must report the server was removed");

    assert!(
        servers
            .find_by_id(server.id)
            .await
            .expect("query")
            .is_none(),
        "server row must be gone"
    );
    assert!(
        channels
            .find_by_id(channel.id)
            .await
            .expect("query")
            .is_none(),
        "ON DELETE CASCADE must also remove the server's channels"
    );

    let deleted_again = servers
        .delete(server.id)
        .await
        .expect("delete an already-gone server");
    assert!(
        !deleted_again,
        "deleting an already-gone server must report false, not error"
    );
}
