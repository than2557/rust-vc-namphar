//! Integration tests for Phase 4 (servers + persistent voice channels)
//! against a real PostgreSQL instance, mirroring `tests/voice.rs`. Requires
//! `DATABASE_URL` to point at a database with migrations applied.
//!
//! Uses a fake, in-memory `SfuAdapter` so these tests exercise the real
//! business logic (permissions, the participant cap, persistent-channel
//! lifecycle) without needing a running LiveKit server — the concrete
//! `LiveKitAdapter` itself is exercised by live, manual verification against
//! a real LiveKit deployment (see the Phase 4 milestone report), not here.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use namphar_vc_database::repositories::UserRepository;
use namphar_vc_voice::{
    ChannelName, ParticipantGrants, ParticipantIdentity, SfuAdapter, SfuRoomHandle, SfuToken,
    VoiceError,
};
use sqlx::PgPool;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run voice channel integration tests");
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

#[derive(Default)]
struct FakeSfu {
    calls: Mutex<Vec<String>>,
}

impl FakeSfu {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl SfuAdapter for FakeSfu {
    async fn mint_channel_token(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
        _grants: ParticipantGrants,
        _ttl: Duration,
    ) -> Result<SfuToken, VoiceError> {
        self.calls.lock().unwrap().push(format!(
            "mint_channel_token:{}:{}",
            channel.0, participant.0
        ));
        Ok(SfuToken {
            token: "fake-jwt".to_string(),
            ws_url: "wss://fake.local".to_string(),
        })
    }

    async fn ensure_room(&self, channel: &ChannelName) -> Result<SfuRoomHandle, VoiceError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("ensure_room:{}", channel.0));
        Ok(SfuRoomHandle {
            room_name: channel.0.clone(),
        })
    }

    async fn remove_participant(
        &self,
        channel: &ChannelName,
        participant: &ParticipantIdentity,
    ) -> Result<(), VoiceError> {
        self.calls.lock().unwrap().push(format!(
            "remove_participant:{}:{}",
            channel.0, participant.0
        ));
        Ok(())
    }

    async fn close_room(&self, channel: &ChannelName) -> Result<(), VoiceError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("close_room:{}", channel.0));
        Ok(())
    }
}

#[tokio::test]
async fn owner_creates_server_and_channel_visible_to_members_at_zero_count() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_create").await;
    let member = create_test_user(&pool, "member_create").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "  Test Server  ")
        .await
        .expect("create server");
    assert_eq!(server.name, "Test Server");

    namphar_vc_voice::join_server(&pool, server.id, member.id)
        .await
        .expect("join server");

    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");
    assert_eq!(channel.member_count, 0);
    assert!(sfu.calls().iter().any(|c| c.starts_with("ensure_room:")));

    let view = namphar_vc_voice::get_server(&pool, server.id, member.id)
        .await
        .expect("member can view server");
    assert_eq!(view.channels.len(), 1);
    assert_eq!(view.channels[0].member_count, 0);
    assert!(view.channels[0].members.is_empty());
}

#[tokio::test]
async fn only_the_server_owner_may_create_or_delete_a_channel() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_authz").await;
    let other = create_test_user(&pool, "other_authz").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Authz Server")
        .await
        .expect("create server");
    namphar_vc_voice::join_server(&pool, server.id, other.id)
        .await
        .expect("join server");

    let by_non_owner =
        namphar_vc_voice::create_channel(&pool, &sfu, server.id, other.id, "nope").await;
    assert!(by_non_owner.is_err());

    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("owner creates channel");

    let delete_by_non_owner =
        namphar_vc_voice::delete_channel(&pool, &sfu, channel.id, other.id).await;
    assert!(delete_by_non_owner.is_err());

    namphar_vc_voice::delete_channel(&pool, &sfu, channel.id, owner.id)
        .await
        .expect("owner deletes channel");
    assert!(sfu.calls().iter().any(|c| c.starts_with("close_room:")));
}

#[tokio::test]
async fn only_server_members_may_join_a_channel() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_join").await;
    let outsider = create_test_user(&pool, "outsider_join").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Join Server")
        .await
        .expect("create server");
    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");

    let result = namphar_vc_voice::join_channel(&pool, channel.id, outsider.id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn leaving_a_channel_does_not_delete_it_even_at_zero_members() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_persist").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Persist Server")
        .await
        .expect("create server");
    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");

    let (_, joined) = namphar_vc_voice::join_channel(&pool, channel.id, owner.id)
        .await
        .expect("join channel");
    assert_eq!(joined.member_count, 1);

    let left = namphar_vc_voice::leave_channel(&pool, channel.id, owner.id)
        .await
        .expect("leave channel");
    assert_eq!(left.member_count, 0);

    let view = namphar_vc_voice::get_server(&pool, server.id, owner.id)
        .await
        .expect("channel still listed");
    assert_eq!(view.channels.len(), 1);
    assert_eq!(view.channels[0].member_count, 0);
}

#[tokio::test]
async fn joining_a_channel_already_at_the_participant_cap_is_rejected() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_cap").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Cap Server")
        .await
        .expect("create server");
    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");
    assert_eq!(channel.max_participants, 20);

    let mut members = Vec::new();
    for i in 0..20 {
        let user = create_test_user(&pool, &format!("cap_member_{i}")).await;
        namphar_vc_voice::join_server(&pool, server.id, user.id)
            .await
            .expect("join server");
        namphar_vc_voice::join_channel(&pool, channel.id, user.id)
            .await
            .expect("join channel up to the cap");
        members.push(user.id);
    }
    assert_eq!(members.iter().collect::<HashSet<_>>().len(), 20);

    let one_more = create_test_user(&pool, "cap_member_overflow").await;
    namphar_vc_voice::join_server(&pool, server.id, one_more.id)
        .await
        .expect("join server");
    let result = namphar_vc_voice::join_channel(&pool, channel.id, one_more.id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn mint_token_implicitly_joins_when_not_already_a_member() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_token").await;
    let member = create_test_user(&pool, "member_token").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Token Server")
        .await
        .expect("create server");
    namphar_vc_voice::join_server(&pool, server.id, member.id)
        .await
        .expect("join server");
    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");

    let config = test_config();
    let (response, implicit_join) =
        namphar_vc_voice::mint_channel_token(&pool, &sfu, &config, channel.id, member.id)
            .await
            .expect("mint token");
    assert_eq!(response.token, "fake-jwt");
    let change = implicit_join.expect("token mint performed an implicit join");
    assert_eq!(change.member_count, 1);
    assert!(
        sfu.calls()
            .iter()
            .any(|c| c.starts_with("mint_channel_token:"))
    );
}

#[tokio::test]
async fn owner_can_kick_a_participant_and_the_channel_remains_listed() {
    let pool = pool().await;
    let sfu = FakeSfu::default();
    let owner = create_test_user(&pool, "owner_kick").await;
    let member = create_test_user(&pool, "member_kick").await;

    let server = namphar_vc_voice::create_server(&pool, owner.id, "Kick Server")
        .await
        .expect("create server");
    namphar_vc_voice::join_server(&pool, server.id, member.id)
        .await
        .expect("join server");
    let channel = namphar_vc_voice::create_channel(&pool, &sfu, server.id, owner.id, "general")
        .await
        .expect("create channel");
    namphar_vc_voice::join_channel(&pool, channel.id, member.id)
        .await
        .expect("member joins");

    let non_owner_kick =
        namphar_vc_voice::kick_participant(&pool, &sfu, channel.id, member.id, owner.id).await;
    assert!(non_owner_kick.is_err());

    let change = namphar_vc_voice::kick_participant(&pool, &sfu, channel.id, owner.id, member.id)
        .await
        .expect("owner kicks member");
    assert_eq!(change.member_count, 0);
    assert!(
        sfu.calls()
            .iter()
            .any(|c| c.starts_with("remove_participant:"))
    );

    let view = namphar_vc_voice::get_server(&pool, server.id, owner.id)
        .await
        .expect("channel still listed after kick");
    assert_eq!(view.channels.len(), 1);
}

fn test_config() -> namphar_vc_config::AppConfig {
    namphar_vc_config::AppConfig {
        bind_address: "0.0.0.0:8080".into(),
        database_url: "postgres://localhost/test".into(),
        redis_url: None,
        jwt_secret: "test".into(),
        access_token_ttl_seconds: 900,
        refresh_token_ttl_seconds: 2_592_000,
        livekit_url: None,
        livekit_internal_url: None,
        livekit_api_key: None,
        livekit_api_secret: None,
        livekit_token_ttl_seconds: 60,
        cors_allowed_origins: vec![],
        turn_realm: "namphar-vc.local".into(),
        turn_static_auth_secret: None,
        turn_public_host: "localhost".into(),
        turn_listen_port: 3478,
        turn_tls_port: Some(5349),
        turn_credential_ttl_seconds: 3600,
        attachments_dir: "./data/attachments".into(),
        avatars_dir: "./data/avatars".into(),
    }
}
