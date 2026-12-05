//! Integration tests against a real PostgreSQL instance, mirroring
//! `crates/notifications/tests/notifications.rs`. Requires `DATABASE_URL` to
//! point at a database with migrations applied.

use namphar_vc_database::repositories::UserRepository;
use namphar_vc_protocol::rest::user::UpdateCurrentUserRequest;
use namphar_vc_users::AvatarStorage;
use sqlx::PgPool;

/// In-memory [`AvatarStorage`] test double — same DI rationale as
/// `namphar_vc_messaging::tests`' `FakeAttachmentStorage`, so these tests
/// never touch the real filesystem.
struct FakeAvatarStorage {
    files: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
}

impl FakeAvatarStorage {
    fn new() -> Self {
        Self {
            files: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

#[async_trait::async_trait]
impl AvatarStorage for FakeAvatarStorage {
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String> {
        let file_name = format!("{}.{extension}", namphar_vc_common::new_id());
        self.files
            .lock()
            .unwrap()
            .insert(file_name.clone(), bytes.to_vec());
        Ok(file_name)
    }

    async fn read(&self, file_name: &str) -> std::io::Result<Vec<u8>> {
        self.files
            .lock()
            .unwrap()
            .get(file_name)
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"))
    }
}

/// A minimal valid PNG signature — enough for `infer` to sniff `image/png`.
const PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// A minimal ZIP signature — sniffs to `application/zip`, which is not on
/// `ALLOWED_AVATAR_MIME_TYPES`.
const ZIP_BYTES: &[u8] = &[0x50, 0x4B, 0x03, 0x04, 0, 0, 0, 0, 0, 0, 0, 0];

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run users integration tests");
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
async fn get_current_user_defaults_when_no_profile_row_exists() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    let dto = namphar_vc_users::get_current_user(&pool, alice.id)
        .await
        .expect("get_current_user");

    assert_eq!(dto.username, alice.username);
    assert_eq!(dto.avatar_url, None);
    assert_eq!(dto.bio, None);
}

#[tokio::test]
async fn update_current_user_updates_display_name_and_bio() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    let dto = namphar_vc_users::update_current_user(
        &pool,
        alice.id,
        UpdateCurrentUserRequest {
            display_name: Some("Alice Updated".to_string()),
            bio: Some("Crab enthusiast.".to_string()),
        },
    )
    .await
    .expect("update_current_user");

    assert_eq!(dto.display_name, "Alice Updated");
    assert_eq!(dto.bio.as_deref(), Some("Crab enthusiast."));

    // A partial update that only touches display_name leaves bio untouched.
    let dto = namphar_vc_users::update_current_user(
        &pool,
        alice.id,
        UpdateCurrentUserRequest {
            display_name: Some("Alice Again".to_string()),
            bio: None,
        },
    )
    .await
    .expect("partial update_current_user");

    assert_eq!(dto.display_name, "Alice Again");
    assert_eq!(dto.bio.as_deref(), Some("Crab enthusiast."));
}

#[tokio::test]
async fn update_current_user_rejects_empty_display_name() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    let err = namphar_vc_users::update_current_user(
        &pool,
        alice.id,
        UpdateCurrentUserRequest {
            display_name: Some("   ".to_string()),
            bio: None,
        },
    )
    .await
    .expect_err("empty display_name should be rejected");

    assert!(matches!(err, namphar_vc_core::AppError::Validation(_)));
}

#[tokio::test]
async fn update_current_user_rejects_overlong_bio() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let overlong_bio = "a".repeat(namphar_vc_users::MAX_BIO_LEN + 1);

    let err = namphar_vc_users::update_current_user(
        &pool,
        alice.id,
        UpdateCurrentUserRequest {
            display_name: None,
            bio: Some(overlong_bio),
        },
    )
    .await
    .expect_err("overlong bio should be rejected");

    assert!(matches!(err, namphar_vc_core::AppError::Validation(_)));
}

#[tokio::test]
async fn get_public_profile_excludes_email() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;

    let public = namphar_vc_users::get_public_profile(&pool, alice.id)
        .await
        .expect("get_public_profile");

    assert_eq!(public.username, alice.username);
    assert_eq!(public.avatar_url, None);
}

#[tokio::test]
async fn get_public_profile_not_found_for_unknown_user() {
    let pool = pool().await;

    let err = namphar_vc_users::get_public_profile(&pool, namphar_vc_common::new_id())
        .await
        .expect_err("unknown user should 404");

    assert!(matches!(err, namphar_vc_core::AppError::NotFound));
}

#[tokio::test]
async fn update_avatar_sets_avatar_url_on_profile() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let storage = FakeAvatarStorage::new();

    let dto = namphar_vc_users::update_avatar(&pool, &storage, alice.id, PNG_BYTES)
        .await
        .expect("update_avatar");

    let avatar_url = dto.avatar_url.expect("avatar_url set");
    assert!(avatar_url.starts_with("/avatars/"));
    assert!(avatar_url.ends_with(".png"));

    // Reflected back by a fresh read, not just the mutation's own response.
    let refetched = namphar_vc_users::get_current_user(&pool, alice.id)
        .await
        .expect("get_current_user");
    assert_eq!(refetched.avatar_url, Some(avatar_url));
}

#[tokio::test]
async fn update_avatar_rejects_oversized_file() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let storage = FakeAvatarStorage::new();
    let oversized = vec![0u8; namphar_vc_users::MAX_AVATAR_SIZE_BYTES + 1];

    let err = namphar_vc_users::update_avatar(&pool, &storage, alice.id, &oversized)
        .await
        .expect_err("oversized avatar should be rejected");

    assert!(matches!(err, namphar_vc_core::AppError::PayloadTooLarge(_)));
}

#[tokio::test]
async fn update_avatar_rejects_non_image_type() {
    let pool = pool().await;
    let alice = create_test_user(&pool, "alice").await;
    let storage = FakeAvatarStorage::new();

    let err = namphar_vc_users::update_avatar(&pool, &storage, alice.id, ZIP_BYTES)
        .await
        .expect_err("a zip file should be rejected");

    assert!(matches!(err, namphar_vc_core::AppError::Validation(_)));
}
