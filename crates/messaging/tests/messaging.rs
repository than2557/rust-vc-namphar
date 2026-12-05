//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/database/tests/repositories.rs`. Requires `DATABASE_URL` to point
//! at a database with migrations applied.

use namphar_vc_database::repositories::{ServerRepository, UserRepository};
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
async fn create_group_conversation_adds_owner_and_members_with_correct_roles() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_group").await;
    let bob = create_test_user(&pool, "bob_group").await;
    let carol = create_test_user(&pool, "carol_group").await;

    let conversation = namphar_vc_messaging::create_group_conversation(
        &pool,
        alice.id,
        "project-team",
        None,
        &[bob.id, carol.id],
    )
    .await
    .expect("create group");

    assert_eq!(conversation.kind, "group");
    assert_eq!(conversation.member_count, 3);

    let members = namphar_vc_messaging::list_members(&pool, conversation.id, alice.id)
        .await
        .expect("list members");
    assert_eq!(members.len(), 3);
    let alice_role = members
        .iter()
        .find(|m| m.user_id == alice.id)
        .expect("alice present")
        .role
        .clone();
    assert_eq!(alice_role, "owner");
    let bob_role = members
        .iter()
        .find(|m| m.user_id == bob.id)
        .expect("bob present")
        .role
        .clone();
    assert_eq!(bob_role, "member");
}

#[tokio::test]
async fn group_conversation_requires_a_name_and_at_least_one_other_member() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_group_empty").await;
    let bob = create_test_user(&pool, "bob_group_empty").await;

    let no_name =
        namphar_vc_messaging::create_group_conversation(&pool, alice.id, "", None, &[bob.id]).await;
    assert!(no_name.is_err());

    let no_members =
        namphar_vc_messaging::create_group_conversation(&pool, alice.id, "team", None, &[]).await;
    assert!(no_members.is_err());
}

#[tokio::test]
async fn owner_can_add_and_remove_group_members_but_a_plain_member_cannot() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_manage").await;
    let bob = create_test_user(&pool, "bob_manage").await;
    let carol = create_test_user(&pool, "carol_manage").await;

    let conversation =
        namphar_vc_messaging::create_group_conversation(&pool, alice.id, "team", None, &[bob.id])
            .await
            .expect("create group");

    let (membership, recipients) =
        namphar_vc_messaging::add_member(&pool, conversation.id, alice.id, carol.id)
            .await
            .expect("owner adds carol");
    assert_eq!(membership.user_id, carol.id);
    assert_eq!(membership.role, "member");
    assert_eq!(recipients.len(), 3);

    // carol (a plain member) may not add or remove others
    let dana = create_test_user(&pool, "dana_manage").await;
    let forbidden_add =
        namphar_vc_messaging::add_member(&pool, conversation.id, carol.id, dana.id).await;
    assert!(forbidden_add.is_err());
    let forbidden_remove =
        namphar_vc_messaging::remove_member(&pool, conversation.id, carol.id, bob.id).await;
    assert!(forbidden_remove.is_err());

    // the owner can remove carol
    let recipients =
        namphar_vc_messaging::remove_member(&pool, conversation.id, alice.id, carol.id)
            .await
            .expect("owner removes carol");
    assert!(recipients.contains(&carol.id));

    let members = namphar_vc_messaging::list_members(&pool, conversation.id, alice.id)
        .await
        .expect("list members");
    assert!(!members.iter().any(|m| m.user_id == carol.id));

    // a member may always remove themselves
    namphar_vc_messaging::remove_member(&pool, conversation.id, bob.id, bob.id)
        .await
        .expect("bob leaves");
    let members_after_leave = namphar_vc_messaging::list_members(&pool, conversation.id, alice.id)
        .await
        .expect("list members after leave");
    assert!(!members_after_leave.iter().any(|m| m.user_id == bob.id));
}

#[tokio::test]
async fn group_messages_are_sent_and_listed_identically_to_direct_messages() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_group_msg").await;
    let bob = create_test_user(&pool, "bob_group_msg").await;
    let carol = create_test_user(&pool, "carol_group_msg").await;

    let conversation = namphar_vc_messaging::create_group_conversation(
        &pool,
        alice.id,
        "team-msg",
        None,
        &[bob.id, carol.id],
    )
    .await
    .expect("create group");

    let (_msg, recipients) =
        namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi team")
            .await
            .expect("send to group");
    assert_eq!(recipients.len(), 2);
    assert!(recipients.contains(&bob.id));
    assert!(recipients.contains(&carol.id));

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, carol.id, None, None)
        .await
        .expect("carol can list group messages");
    assert_eq!(page.items.len(), 1);
}

#[tokio::test]
async fn creating_a_server_scoped_group_conversation_requires_server_membership() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_server_group").await;
    let bob = create_test_user(&pool, "bob_server_group").await;
    let outsider = create_test_user(&pool, "outsider_server_group").await;

    let server = ServerRepository::new(&pool)
        .create(namphar_vc_common::new_id(), "alice's server", alice.id)
        .await
        .expect("create server");

    let ok = namphar_vc_messaging::create_group_conversation(
        &pool,
        alice.id,
        "server-chat",
        Some(server.id),
        &[bob.id],
    )
    .await
    .expect("member of the server may create a scoped group");
    assert_eq!(ok.server_id, Some(server.id));

    let forbidden = namphar_vc_messaging::create_group_conversation(
        &pool,
        outsider.id,
        "server-chat-2",
        Some(server.id),
        &[bob.id],
    )
    .await;
    assert!(forbidden.is_err());
}

#[tokio::test]
async fn listing_conversations_works_for_a_user_whose_only_conversation_is_a_group() {
    // Regression test: `other_user_id`/`other_username`/`other_display_name`
    // come from a LEFT JOIN that only matches for `kind = 'direct'` rows: for
    // a group conversation they're genuinely NULL. sqlx's nullability
    // inference traced them back to `users`' NOT NULL columns and decoded
    // them as non-optional, so this 500'd in live testing the moment a user
    // had a group conversation and no direct ones (`conversation_repository.rs`
    // now overrides with `AS "other_user_id?"` etc).
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_list_group").await;
    let bob = create_test_user(&pool, "bob_list_group").await;

    namphar_vc_messaging::create_group_conversation(&pool, alice.id, "team", None, &[bob.id])
        .await
        .expect("create group");

    let conversations = namphar_vc_messaging::list_conversations(&pool, bob.id)
        .await
        .expect("list conversations for a group-only member");
    assert_eq!(conversations.len(), 1);
    assert_eq!(conversations[0].kind, "group");
    assert!(conversations[0].other_user.is_none());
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

#[tokio::test]
async fn author_can_edit_their_own_message() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_edit").await;
    let bob = create_test_user(&pool, "bob_edit").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "oops")
        .await
        .expect("send message");

    let (updated, recipients) =
        namphar_vc_messaging::edit_message(&pool, message.id, alice.id, "fixed")
            .await
            .expect("author edits own message");
    assert_eq!(updated.body.as_deref(), Some("fixed"));
    assert!(updated.is_edited);
    assert_eq!(recipients, vec![bob.id]);
}

#[tokio::test]
async fn non_author_non_moderator_cannot_edit_or_delete_a_message() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_edit_forbidden").await;
    let bob = create_test_user(&pool, "bob_edit_forbidden").await;
    let carol = create_test_user(&pool, "carol_edit_forbidden").await;

    let conversation = namphar_vc_messaging::create_group_conversation(
        &pool,
        alice.id,
        "edit-team",
        None,
        &[bob.id, carol.id],
    )
    .await
    .expect("create group");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, bob.id, "hi")
        .await
        .expect("bob sends message");

    let forbidden_edit =
        namphar_vc_messaging::edit_message(&pool, message.id, carol.id, "edited by carol").await;
    assert!(forbidden_edit.is_err());

    let forbidden_delete = namphar_vc_messaging::delete_message(&pool, message.id, carol.id).await;
    assert!(forbidden_delete.is_err());
}

#[tokio::test]
async fn owner_can_edit_and_delete_another_members_message_in_a_group() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_mod").await;
    let bob = create_test_user(&pool, "bob_mod").await;

    let conversation = namphar_vc_messaging::create_group_conversation(
        &pool,
        alice.id,
        "mod-team",
        None,
        &[bob.id],
    )
    .await
    .expect("create group");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, bob.id, "hi")
        .await
        .expect("bob sends message");

    let (edited, _) = namphar_vc_messaging::edit_message(&pool, message.id, alice.id, "moderated")
        .await
        .expect("owner edits another member's message");
    assert_eq!(edited.body.as_deref(), Some("moderated"));

    let (deleted, _) = namphar_vc_messaging::delete_message(&pool, message.id, alice.id)
        .await
        .expect("owner deletes another member's message");
    assert!(deleted.is_deleted);
    assert!(deleted.body.is_none());
}

#[tokio::test]
async fn deleting_an_already_deleted_message_fails() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_double_delete").await;
    let bob = create_test_user(&pool, "bob_double_delete").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "bye")
        .await
        .expect("send message");

    namphar_vc_messaging::delete_message(&pool, message.id, alice.id)
        .await
        .expect("first delete succeeds");

    let second_delete = namphar_vc_messaging::delete_message(&pool, message.id, alice.id).await;
    assert!(second_delete.is_err());

    let edit_after_delete =
        namphar_vc_messaging::edit_message(&pool, message.id, alice.id, "too late").await;
    assert!(edit_after_delete.is_err());
}

#[tokio::test]
async fn a_tombstoned_message_still_appears_in_history_with_no_body() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_tombstone").await;
    let bob = create_test_user(&pool, "bob_tombstone").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (_first, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "one")
        .await
        .expect("send first");
    let (second, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "two")
        .await
        .expect("send second");

    namphar_vc_messaging::delete_message(&pool, second.id, alice.id)
        .await
        .expect("delete second message");

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, bob.id, None, None)
        .await
        .expect("list history");
    assert_eq!(
        page.items.len(),
        2,
        "tombstoned message must not vanish from history"
    );
    let tombstone = page
        .items
        .iter()
        .find(|m| m.id == second.id)
        .expect("tombstoned message still present");
    assert!(tombstone.is_deleted);
    assert!(tombstone.body.is_none());
}
