//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/database/tests/repositories.rs`. Requires `DATABASE_URL` to point
//! at a database with migrations applied.

use namphar_vc_database::repositories::UserRepository;
use sqlx::PgPool;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run messaging integration tests");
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
async fn create_direct_conversation_is_idempotent_between_the_same_pair() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let bob = create_test_user(&pool, "bob").await;

    let (first, first_is_new) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("first create");
    let (second, second_is_new) =
        namphar_vc_messaging::create_direct_conversation(&pool, bob.id, alice.id)
            .await
            .expect("second create, reversed caller/other");

    assert_eq!(
        first.id, second.id,
        "the same pair must be routed to the same direct conversation"
    );
    assert!(first_is_new);
    assert!(!second_is_new);
}

#[tokio::test]
async fn cannot_start_a_direct_conversation_with_yourself() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "self_dm").await;

    let result = namphar_vc_messaging::create_direct_conversation(&pool, alice.id, alice.id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn send_and_list_messages_round_trips_with_keyset_pagination() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_msg").await;
    let bob = create_test_user(&pool, "bob_msg").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");

    let (_msg1, recipients1) =
        namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "first")
            .await
            .expect("send first");
    assert_eq!(recipients1, vec![bob.id]);

    let (_msg2, _) = namphar_vc_messaging::send_message(&pool, conversation.id, bob.id, "second")
        .await
        .expect("send second");
    let (_msg3, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "third")
        .await
        .expect("send third");

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, alice.id, Some(2), None)
        .await
        .expect("list first page");
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].body.as_deref(), Some("third"));
    assert_eq!(page.items[1].body.as_deref(), Some("second"));
    let next_cursor = page.next_cursor.expect("more pages remain");

    let page2 = namphar_vc_messaging::list_messages(
        &pool,
        conversation.id,
        alice.id,
        Some(2),
        Some(&next_cursor),
    )
    .await
    .expect("list second page");
    assert_eq!(page2.items.len(), 1);
    assert_eq!(page2.items[0].body.as_deref(), Some("first"));
    assert!(page2.next_cursor.is_none());
}

#[tokio::test]
async fn non_member_cannot_send_or_list_messages() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_priv").await;
    let bob = create_test_user(&pool, "bob_priv").await;
    let carol = create_test_user(&pool, "carol_priv").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");

    let send_result =
        namphar_vc_messaging::send_message(&pool, conversation.id, carol.id, "intrusion").await;
    assert!(send_result.is_err());

    let list_result =
        namphar_vc_messaging::list_messages(&pool, conversation.id, carol.id, None, None).await;
    assert!(list_result.is_err());
}

#[tokio::test]
async fn marking_a_message_read_clears_the_recipients_unread_count() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_unread").await;
    let bob = create_test_user(&pool, "bob_unread").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");

    let (message, _) =
        namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi bob")
            .await
            .expect("send message");

    let before = namphar_vc_messaging::list_conversations(&pool, bob.id)
        .await
        .expect("list conversations before read");
    let summary_before = before
        .iter()
        .find(|c| c.id == conversation.id)
        .expect("conversation present");
    assert_eq!(summary_before.unread_count, 1);

    namphar_vc_messaging::mark_receipt(&pool, message.id, bob.id, "read")
        .await
        .expect("mark read");

    let after = namphar_vc_messaging::list_conversations(&pool, bob.id)
        .await
        .expect("list conversations after read");
    let summary_after = after
        .iter()
        .find(|c| c.id == conversation.id)
        .expect("conversation present");
    assert_eq!(summary_after.unread_count, 0);
}
