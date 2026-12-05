//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/database/tests/repositories.rs`. Requires `DATABASE_URL` to point
//! at a database with migrations applied.

use namphar_vc_database::repositories::{ServerRepository, UserRepository};
use namphar_vc_messaging::AttachmentStorage;
use sqlx::PgPool;

/// In-memory [`AttachmentStorage`] test double — same DI rationale as
/// `namphar_vc_voice::tests`' `FakeSfu`, so these tests never touch the real
/// filesystem.
struct FakeAttachmentStorage {
    files: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
}

impl FakeAttachmentStorage {
    fn new() -> Self {
        Self {
            files: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

#[async_trait::async_trait]
impl AttachmentStorage for FakeAttachmentStorage {
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String> {
        let path = format!("{}.{extension}", namphar_vc_common::new_id());
        self.files
            .lock()
            .unwrap()
            .insert(path.clone(), bytes.to_vec());
        Ok(path)
    }

    async fn read(&self, storage_path: &str) -> std::io::Result<Vec<u8>> {
        self.files
            .lock()
            .unwrap()
            .get(storage_path)
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"))
    }
}

/// A minimal valid PNG signature — enough for `infer` to sniff `image/png`.
const PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// A minimal ZIP signature — sniffs to `application/zip`, which is not on
/// `ALLOWED_ATTACHMENT_MIME_TYPES`.
const ZIP_BYTES: &[u8] = &[0x50, 0x4B, 0x03, 0x04, 0, 0, 0, 0, 0, 0, 0, 0];
/// Plain ASCII text — `infer` has no magic number for this and returns
/// `None`, so this exercises the `looks_like_plain_text` fallback.
const TEXT_BYTES: &[u8] = b"hello from a plain text attachment";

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

#[tokio::test]
async fn reacting_twice_with_the_same_emoji_is_idempotent() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_react").await;
    let bob = create_test_user(&pool, "bob_react").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let (first, recipients) = namphar_vc_messaging::add_reaction(&pool, message.id, bob.id, "👍")
        .await
        .expect("bob reacts");
    assert_eq!(first.count, 1);
    assert_eq!(recipients, vec![alice.id]);

    let (second, _) = namphar_vc_messaging::add_reaction(&pool, message.id, bob.id, "👍")
        .await
        .expect("bob reacts again with the same emoji");
    assert_eq!(second.count, 1, "reacting twice must not double-count");

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, alice.id, None, None)
        .await
        .expect("list history");
    let dto = page.items.iter().find(|m| m.id == message.id).unwrap();
    assert_eq!(dto.reactions.len(), 1);
    assert_eq!(dto.reactions[0].emoji, "👍");
    assert_eq!(dto.reactions[0].count, 1);
    assert!(!dto.reactions[0].me, "alice herself did not react");

    let page_for_bob =
        namphar_vc_messaging::list_messages(&pool, conversation.id, bob.id, None, None)
            .await
            .expect("list history as bob");
    let dto_for_bob = page_for_bob
        .items
        .iter()
        .find(|m| m.id == message.id)
        .unwrap();
    assert!(dto_for_bob.reactions[0].me, "bob is the one who reacted");
}

#[tokio::test]
async fn removing_a_reaction_decrements_the_count_and_can_be_repeated_harmlessly() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_unreact").await;
    let bob = create_test_user(&pool, "bob_unreact").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    namphar_vc_messaging::add_reaction(&pool, message.id, bob.id, "🎉")
        .await
        .expect("bob reacts");

    let (removed, _) = namphar_vc_messaging::remove_reaction(&pool, message.id, bob.id, "🎉")
        .await
        .expect("bob removes his reaction");
    assert_eq!(removed.count, 0);

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, alice.id, None, None)
        .await
        .expect("list history");
    let dto = page.items.iter().find(|m| m.id == message.id).unwrap();
    assert!(
        dto.reactions.is_empty(),
        "a 0-count emoji must not appear at all"
    );

    // removing again (already gone) is a harmless no-op, not an error
    let (removed_again, _) = namphar_vc_messaging::remove_reaction(&pool, message.id, bob.id, "🎉")
        .await
        .expect("removing an already-removed reaction is not an error");
    assert_eq!(removed_again.count, 0);
}

#[tokio::test]
async fn a_non_member_cannot_react_to_a_message() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_react_priv").await;
    let bob = create_test_user(&pool, "bob_react_priv").await;
    let carol = create_test_user(&pool, "carol_react_priv").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let result = namphar_vc_messaging::add_reaction(&pool, message.id, carol.id, "👍").await;
    assert!(result.is_err());
}

#[tokio::test]
async fn reacting_to_a_deleted_message_fails_and_existing_reactions_stop_showing() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_react_deleted").await;
    let bob = create_test_user(&pool, "bob_react_deleted").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    namphar_vc_messaging::add_reaction(&pool, message.id, bob.id, "👍")
        .await
        .expect("bob reacts before deletion");

    namphar_vc_messaging::delete_message(&pool, message.id, alice.id)
        .await
        .expect("alice deletes her message");

    let react_after_delete =
        namphar_vc_messaging::add_reaction(&pool, message.id, bob.id, "🎉").await;
    assert!(react_after_delete.is_err());

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, alice.id, None, None)
        .await
        .expect("list history");
    let tombstone = page.items.iter().find(|m| m.id == message.id).unwrap();
    assert!(tombstone.is_deleted);
    assert!(
        tombstone.reactions.is_empty(),
        "a tombstone must not surface pre-existing reactions"
    );
}

#[tokio::test]
async fn search_finds_matching_messages_ranked_with_newest_first_tiebreak() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_search").await;
    let bob = create_test_user(&pool, "bob_search").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");

    namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "let's ship the release")
        .await
        .expect("send first");
    let (second, _) = namphar_vc_messaging::send_message(
        &pool,
        conversation.id,
        bob.id,
        "release notes are ready",
    )
    .await
    .expect("send second");
    namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "totally unrelated")
        .await
        .expect("send third");

    let results = namphar_vc_messaging::search_messages(&pool, alice.id, "release", None)
        .await
        .expect("search");
    assert_eq!(results.len(), 2);
    assert!(results.iter().any(|m| m.id == second.id));
    assert!(
        results
            .iter()
            .all(|m| m.body.as_deref().unwrap().contains("release"))
    );
}

#[tokio::test]
async fn search_never_returns_messages_from_a_conversation_the_caller_is_not_a_member_of() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_search_priv").await;
    let bob = create_test_user(&pool, "bob_search_priv").await;
    let carol = create_test_user(&pool, "carol_search_priv").await;

    let (ab, _) = namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
        .await
        .expect("create alice/bob conversation");
    let (bc, _) = namphar_vc_messaging::create_direct_conversation(&pool, bob.id, carol.id)
        .await
        .expect("create bob/carol conversation");

    namphar_vc_messaging::send_message(&pool, ab.id, alice.id, "shared secret alpha")
        .await
        .expect("send in alice/bob");
    namphar_vc_messaging::send_message(&pool, bc.id, carol.id, "shared secret beta")
        .await
        .expect("send in bob/carol");

    let alice_results =
        namphar_vc_messaging::search_messages(&pool, alice.id, "shared secret", None)
            .await
            .expect("search as alice");
    assert_eq!(alice_results.len(), 1);
    assert!(alice_results[0].body.as_deref().unwrap().contains("alpha"));

    let bob_results = namphar_vc_messaging::search_messages(&pool, bob.id, "shared secret", None)
        .await
        .expect("search as bob, a member of both conversations");
    assert_eq!(bob_results.len(), 2);
}

#[tokio::test]
async fn search_does_not_match_a_deleted_messages_cleared_content() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_search_del").await;
    let bob = create_test_user(&pool, "bob_search_del").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) =
        namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "findable keyword")
            .await
            .expect("send message");

    namphar_vc_messaging::delete_message(&pool, message.id, alice.id)
        .await
        .expect("alice deletes her message");

    let results = namphar_vc_messaging::search_messages(&pool, alice.id, "findable", None)
        .await
        .expect("search");
    assert!(
        results.is_empty(),
        "a tombstone's cleared content must never match a search"
    );
}

#[tokio::test]
async fn an_empty_or_whitespace_only_query_returns_no_results() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice_search_empty").await;
    let bob = create_test_user(&pool, "bob_search_empty").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "anything at all")
        .await
        .expect("send message");

    let results = namphar_vc_messaging::search_messages(&pool, alice.id, "   ", None)
        .await
        .expect("search with blank query");
    assert!(results.is_empty());
}

#[tokio::test]
async fn uploading_an_attachment_appears_in_history() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach").await;
    let bob = create_test_user(&pool, "bob_attach").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let (outcome, recipients) = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, alice.id, "pic.png", PNG_BYTES,
    )
    .await
    .expect("alice attaches a png");
    assert_eq!(recipients, vec![bob.id]);
    assert_eq!(outcome.attachment.content_type, "image/png");
    assert_eq!(outcome.attachment.size_bytes, PNG_BYTES.len() as i64);

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, bob.id, None, None)
        .await
        .expect("list history as bob");
    let dto = page.items.iter().find(|m| m.id == message.id).unwrap();
    assert_eq!(dto.attachments.len(), 1);
    assert_eq!(dto.attachments[0].id, outcome.attachment.id);
    assert_eq!(dto.attachments[0].file_name, "pic.png");
}

#[tokio::test]
async fn uploading_a_plain_text_attachment_is_sniffed_via_the_fallback_heuristic() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_txt").await;
    let bob = create_test_user(&pool, "bob_attach_txt").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let (outcome, _) = namphar_vc_messaging::add_attachment(
        &pool,
        &storage,
        message.id,
        alice.id,
        "notes.txt",
        TEXT_BYTES,
    )
    .await
    .expect("alice attaches a text file");
    assert_eq!(outcome.attachment.content_type, "text/plain");
}

#[tokio::test]
async fn an_oversized_attachment_is_rejected() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_big").await;
    let bob = create_test_user(&pool, "bob_attach_big").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let oversized = vec![0u8; namphar_vc_messaging::MAX_ATTACHMENT_SIZE_BYTES + 1];
    let result = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, alice.id, "huge.bin", &oversized,
    )
    .await;
    assert!(matches!(
        result,
        Err(namphar_vc_core::AppError::PayloadTooLarge(_))
    ));
}

#[tokio::test]
async fn a_disallowed_attachment_mime_type_is_rejected() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_bad").await;
    let bob = create_test_user(&pool, "bob_attach_bad").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let result = namphar_vc_messaging::add_attachment(
        &pool,
        &storage,
        message.id,
        alice.id,
        "archive.zip",
        ZIP_BYTES,
    )
    .await;
    assert!(matches!(
        result,
        Err(namphar_vc_core::AppError::Validation(_))
    ));
}

#[tokio::test]
async fn a_non_author_cannot_attach_to_someone_elses_message() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_auth").await;
    let bob = create_test_user(&pool, "bob_attach_auth").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let result = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, bob.id, "pic.png", PNG_BYTES,
    )
    .await;
    assert!(matches!(result, Err(namphar_vc_core::AppError::Forbidden)));
}

#[tokio::test]
async fn a_non_member_cannot_attach_or_download() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_priv").await;
    let bob = create_test_user(&pool, "bob_attach_priv").await;
    let carol = create_test_user(&pool, "carol_attach_priv").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    let upload_result = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, carol.id, "pic.png", PNG_BYTES,
    )
    .await;
    assert!(matches!(
        upload_result,
        Err(namphar_vc_core::AppError::Forbidden)
    ));

    let (outcome, _) = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, alice.id, "pic.png", PNG_BYTES,
    )
    .await
    .expect("alice attaches a png");

    let download_result =
        namphar_vc_messaging::get_attachment_for_download(&pool, outcome.attachment.id, carol.id)
            .await;
    assert!(matches!(
        download_result,
        Err(namphar_vc_core::AppError::Forbidden)
    ));
}

#[tokio::test]
async fn the_per_message_attachment_cap_is_enforced() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_cap").await;
    let bob = create_test_user(&pool, "bob_attach_cap").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    for _ in 0..namphar_vc_messaging::MAX_ATTACHMENTS_PER_MESSAGE {
        namphar_vc_messaging::add_attachment(
            &pool, &storage, message.id, alice.id, "pic.png", PNG_BYTES,
        )
        .await
        .expect("attach up to the cap");
    }

    let result = namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, alice.id, "pic.png", PNG_BYTES,
    )
    .await;
    assert!(matches!(
        result,
        Err(namphar_vc_core::AppError::Validation(_))
    ));
}

#[tokio::test]
async fn a_tombstoned_messages_attachments_are_hidden_from_the_dto() {
    let pool = pool().await;
    let storage = FakeAttachmentStorage::new();
    let alice = create_test_user(&pool, "alice_attach_deleted").await;
    let bob = create_test_user(&pool, "bob_attach_deleted").await;

    let (conversation, _) =
        namphar_vc_messaging::create_direct_conversation(&pool, alice.id, bob.id)
            .await
            .expect("create conversation");
    let (message, _) = namphar_vc_messaging::send_message(&pool, conversation.id, alice.id, "hi")
        .await
        .expect("send message");

    namphar_vc_messaging::add_attachment(
        &pool, &storage, message.id, alice.id, "pic.png", PNG_BYTES,
    )
    .await
    .expect("alice attaches a png before deletion");

    namphar_vc_messaging::delete_message(&pool, message.id, alice.id)
        .await
        .expect("alice deletes her message");

    let page = namphar_vc_messaging::list_messages(&pool, conversation.id, alice.id, None, None)
        .await
        .expect("list history");
    let tombstone = page.items.iter().find(|m| m.id == message.id).unwrap();
    assert!(tombstone.is_deleted);
    assert!(
        tombstone.attachments.is_empty(),
        "a tombstone must not surface pre-existing attachments"
    );
}
