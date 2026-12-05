//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/messaging/tests/messaging.rs`. Requires `DATABASE_URL` to point at
//! a database with migrations applied.

use namphar_vc_database::repositories::UserRepository;
use sqlx::PgPool;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run notifications integration tests");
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
async fn notify_mention_creates_a_notification_by_default() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;
    let conversation_id = namphar_vc_common::new_id();
    let message_id = namphar_vc_common::new_id();

    let notification = namphar_vc_notifications::notify_mention(
        &pool,
        bob.id,
        alice.id,
        conversation_id,
        message_id,
    )
    .await
    .expect("notify_mention")
    .expect("notification created");

    assert_eq!(notification.kind, "mention");
    assert_eq!(
        notification.payload["actor_id"].as_str().unwrap(),
        alice.id.to_string()
    );
    assert_eq!(
        notification.payload["message_id"].as_str().unwrap(),
        message_id.to_string()
    );
    assert!(notification.read_at.is_none());
}

#[tokio::test]
async fn a_disabled_preference_suppresses_that_kind_of_notification() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;

    namphar_vc_notifications::update_preferences(&pool, bob.id, Some(false), None, None)
        .await
        .expect("disable mentions");

    let result = namphar_vc_notifications::notify_mention(
        &pool,
        bob.id,
        alice.id,
        namphar_vc_common::new_id(),
        namphar_vc_common::new_id(),
    )
    .await
    .expect("notify_mention");
    assert!(result.is_none());

    // Direct messages weren't touched by the update above.
    let dm = namphar_vc_notifications::notify_direct_message(
        &pool,
        bob.id,
        alice.id,
        namphar_vc_common::new_id(),
        namphar_vc_common::new_id(),
    )
    .await
    .expect("notify_direct_message");
    assert!(dm.is_some());
}

#[tokio::test]
async fn notify_missed_call_respects_the_calls_preference() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;
    let call_id = namphar_vc_common::new_id();

    namphar_vc_notifications::update_preferences(&pool, bob.id, None, None, Some(false))
        .await
        .expect("disable calls");

    let result = namphar_vc_notifications::notify_missed_call(&pool, bob.id, alice.id, call_id)
        .await
        .expect("notify_missed_call");
    assert!(result.is_none());
}

#[tokio::test]
async fn list_notifications_is_paginated_newest_first() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;

    for _ in 0..3 {
        namphar_vc_notifications::notify_direct_message(
            &pool,
            bob.id,
            alice.id,
            namphar_vc_common::new_id(),
            namphar_vc_common::new_id(),
        )
        .await
        .expect("notify_direct_message")
        .expect("enabled by default");
    }

    let first_page = namphar_vc_notifications::list_notifications(&pool, bob.id, Some(2), None)
        .await
        .expect("list page 1");
    assert_eq!(first_page.items.len(), 2);
    let next_cursor = first_page.next_cursor.expect("more pages remain");

    let second_page =
        namphar_vc_notifications::list_notifications(&pool, bob.id, Some(2), Some(&next_cursor))
            .await
            .expect("list page 2");
    assert_eq!(second_page.items.len(), 1);
    assert!(second_page.next_cursor.is_none());

    // No overlap between pages.
    let page_one_ids: Vec<_> = first_page.items.iter().map(|n| n.id).collect();
    assert!(!page_one_ids.contains(&second_page.items[0].id));
}

#[tokio::test]
async fn unread_count_and_mark_read_update_together() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;

    let notification = namphar_vc_notifications::notify_direct_message(
        &pool,
        bob.id,
        alice.id,
        namphar_vc_common::new_id(),
        namphar_vc_common::new_id(),
    )
    .await
    .expect("notify_direct_message")
    .expect("enabled by default");

    let before = namphar_vc_notifications::unread_count(&pool, bob.id)
        .await
        .expect("unread_count before");
    assert!(before >= 1);

    let marked = namphar_vc_notifications::mark_read(&pool, bob.id, notification.id)
        .await
        .expect("mark_read");
    assert!(marked.read_at.is_some());

    let after = namphar_vc_notifications::unread_count(&pool, bob.id)
        .await
        .expect("unread_count after");
    assert_eq!(after, before - 1);
}

#[tokio::test]
async fn marking_someone_elses_notification_read_is_not_found() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;
    let carol = create_test_user(&pool, "carol").await;

    let notification = namphar_vc_notifications::notify_direct_message(
        &pool,
        bob.id,
        alice.id,
        namphar_vc_common::new_id(),
        namphar_vc_common::new_id(),
    )
    .await
    .expect("notify_direct_message")
    .expect("enabled by default");

    let err = namphar_vc_notifications::mark_read(&pool, carol.id, notification.id)
        .await
        .expect_err("carol does not own this notification");
    assert!(matches!(err, namphar_vc_core::AppError::NotFound));
}

#[tokio::test]
async fn mark_all_read_clears_the_unread_count() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;

    for _ in 0..3 {
        namphar_vc_notifications::notify_direct_message(
            &pool,
            bob.id,
            alice.id,
            namphar_vc_common::new_id(),
            namphar_vc_common::new_id(),
        )
        .await
        .expect("notify_direct_message")
        .expect("enabled by default");
    }

    namphar_vc_notifications::mark_all_read(&pool, bob.id)
        .await
        .expect("mark_all_read");

    let after = namphar_vc_notifications::unread_count(&pool, bob.id)
        .await
        .expect("unread_count after");
    assert_eq!(after, 0);
}

#[tokio::test]
async fn get_preferences_defaults_to_all_enabled_when_no_row_exists() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    let prefs = namphar_vc_notifications::get_preferences(&pool, alice.id)
        .await
        .expect("get_preferences");
    assert!(prefs.mentions_enabled);
    assert!(prefs.direct_messages_enabled);
    assert!(prefs.calls_enabled);
}

#[tokio::test]
async fn update_preferences_is_a_partial_update() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    namphar_vc_notifications::update_preferences(&pool, alice.id, Some(false), None, None)
        .await
        .expect("disable mentions");
    let prefs =
        namphar_vc_notifications::update_preferences(&pool, alice.id, None, Some(false), None)
            .await
            .expect("disable direct messages");

    assert!(!prefs.mentions_enabled);
    assert!(!prefs.direct_messages_enabled);
    assert!(prefs.calls_enabled);
}
