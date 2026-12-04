//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/messaging/tests/messaging.rs`. Requires `DATABASE_URL` to point
//! at a database with migrations applied.

use namphar_vc_database::repositories::UserRepository;
use sqlx::PgPool;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run voice integration tests");
    namphar_vc_database::create_pool(&url)
        .await
        .expect("connect")
}

async fn create_test_user(pool: &PgPool, label: &str) -> namphar_vc_database::models::User {
    let suffix = namphar_vc_common::new_id().simple().to_string();
    UserRepository::new(pool)
        .create(
            namphar_vc_common::new_id(),
            &format!("{label}_{suffix}"),
            &format!("{label}_{suffix}@example.com"),
            "hash",
            label,
        )
        .await
        .expect("create user")
}

#[tokio::test]
async fn cannot_call_yourself() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "self_call").await;

    let result = namphar_vc_voice::place_call(&pool, alice.id, alice.id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn full_lifecycle_ringing_to_accepted_to_ended() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_call").await;
    let bob = create_test_user(&pool, "bob_call").await;

    let call = namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("place call");
    assert_eq!(call.status, "ringing");
    assert!(call.accepted_at.is_none());

    let accepted = namphar_vc_voice::accept_call(&pool, call.id, bob.id)
        .await
        .expect("accept call");
    assert_eq!(accepted.status, "accepted");
    assert!(accepted.accepted_at.is_some());

    let (ended, other) = namphar_vc_voice::end_call(&pool, call.id, alice.id)
        .await
        .expect("end call");
    assert_eq!(ended.status, "ended");
    assert!(ended.ended_at.is_some());
    assert_eq!(other, bob.id);
}

#[tokio::test]
async fn cancelling_a_still_ringing_call_marks_it_missed_not_ended() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_missed").await;
    let bob = create_test_user(&pool, "bob_missed").await;

    let call = namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("place call");

    let (ended, other) = namphar_vc_voice::end_call(&pool, call.id, alice.id)
        .await
        .expect("cancel while ringing");
    assert_eq!(ended.status, "missed");
    assert_eq!(other, bob.id);
}

#[tokio::test]
async fn only_the_callee_may_accept_or_reject() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_authz").await;
    let bob = create_test_user(&pool, "bob_authz").await;

    let call = namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("place call");

    let accept_by_caller = namphar_vc_voice::accept_call(&pool, call.id, alice.id).await;
    assert!(accept_by_caller.is_err());

    let reject_by_caller = namphar_vc_voice::reject_call(&pool, call.id, alice.id).await;
    assert!(reject_by_caller.is_err());
}

#[tokio::test]
async fn a_bystander_cannot_end_someone_elses_call() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_bystander").await;
    let bob = create_test_user(&pool, "bob_bystander").await;
    let carol = create_test_user(&pool, "carol_bystander").await;

    let call = namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("place call");

    let result = namphar_vc_voice::end_call(&pool, call.id, carol.id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn cannot_place_a_second_call_while_either_party_is_busy() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_busy").await;
    let bob = create_test_user(&pool, "bob_busy").await;
    let carol = create_test_user(&pool, "carol_busy").await;

    namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("first call rings");

    let busy_caller = namphar_vc_voice::place_call(&pool, alice.id, carol.id).await;
    assert!(busy_caller.is_err());

    let busy_callee = namphar_vc_voice::place_call(&pool, carol.id, bob.id).await;
    assert!(busy_callee.is_err());
}

#[tokio::test]
async fn relay_is_authorized_only_for_participants_of_an_accepted_call() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_relay").await;
    let bob = create_test_user(&pool, "bob_relay").await;
    let carol = create_test_user(&pool, "carol_relay").await;

    let call = namphar_vc_voice::place_call(&pool, alice.id, bob.id)
        .await
        .expect("place call");

    // Not yet accepted — signaling must not relay.
    assert!(
        namphar_vc_voice::relay_target(&pool, call.id, alice.id)
            .await
            .is_none()
    );

    namphar_vc_voice::accept_call(&pool, call.id, bob.id)
        .await
        .expect("accept call");

    assert_eq!(
        namphar_vc_voice::relay_target(&pool, call.id, alice.id).await,
        Some(bob.id)
    );
    assert_eq!(
        namphar_vc_voice::relay_target(&pool, call.id, bob.id).await,
        Some(alice.id)
    );
    assert!(
        namphar_vc_voice::relay_target(&pool, call.id, carol.id)
            .await
            .is_none()
    );
}
