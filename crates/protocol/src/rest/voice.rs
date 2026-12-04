use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallDto {
    pub id: Id,
    pub caller_id: Id,
    pub callee_id: Id,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub accepted_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCallRequest {
    pub callee_id: Id,
}

/// One entry of the `RTCPeerConnection({ iceServers: [...] })` config the
/// client builds its `RTCPeerConnection` with — mirrors the browser's own
/// `RTCIceServer` shape so the frontend can pass this straight through.
#[derive(Debug, Clone, Serialize)]
pub struct IceServerDto {
    pub urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IceServersResponse {
    pub ice_servers: Vec<IceServerDto>,
    pub ttl_seconds: i64,
}
