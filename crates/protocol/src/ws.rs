//! WebSocket event envelope, matching `docs/api/websocket-events.md`.
//!
//! Dispatch logic for these events is implemented progressively in Phase 2
//! (messaging), Phase 3 (P2P signaling) and Phase 4 (persistent voice
//! channels); this crate only defines the wire shape so every phase speaks
//! the same protocol.

use namphar_vc_common::Id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;

/// Every event sent over the authenticated WebSocket connection is wrapped in
/// this envelope, regardless of direction or event type.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub event_id: Id,
    pub event_type: EventType,
    pub sender_id: Option<Id>,
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: OffsetDateTime,
    /// Present when the event is scoped to a conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<Id>,
    /// Present when the event is scoped to a voice channel or call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_id: Option<Id>,
    pub payload: Value,
}

/// All event types the protocol currently defines, grouped as in the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    // Connection
    #[serde(rename = "connection.established")]
    ConnectionEstablished,
    #[serde(rename = "connection.heartbeat")]
    ConnectionHeartbeat,
    #[serde(rename = "connection.error")]
    ConnectionError,

    // Presence
    #[serde(rename = "presence.online")]
    PresenceOnline,
    #[serde(rename = "presence.offline")]
    PresenceOffline,
    #[serde(rename = "presence.updated")]
    PresenceUpdated,

    // Messaging
    #[serde(rename = "message.created")]
    MessageCreated,
    #[serde(rename = "message.updated")]
    MessageUpdated,
    #[serde(rename = "message.deleted")]
    MessageDeleted,
    #[serde(rename = "message.delivered")]
    MessageDelivered,
    #[serde(rename = "message.read")]
    MessageRead,
    #[serde(rename = "message.typing")]
    MessageTyping,
    #[serde(rename = "message.reaction_added")]
    MessageReactionAdded,
    #[serde(rename = "message.reaction_removed")]
    MessageReactionRemoved,
    #[serde(rename = "message.attachment_added")]
    MessageAttachmentAdded,

    // Conversation membership (Phase 5 — group conversations)
    #[serde(rename = "conversation.member_added")]
    ConversationMemberAdded,
    #[serde(rename = "conversation.member_removed")]
    ConversationMemberRemoved,

    // Calls
    #[serde(rename = "call.incoming")]
    CallIncoming,
    #[serde(rename = "call.accepted")]
    CallAccepted,
    #[serde(rename = "call.rejected")]
    CallRejected,
    #[serde(rename = "call.ended")]
    CallEnded,

    // WebRTC signaling
    #[serde(rename = "webrtc.offer")]
    WebrtcOffer,
    #[serde(rename = "webrtc.answer")]
    WebrtcAnswer,
    #[serde(rename = "webrtc.ice_candidate")]
    WebrtcIceCandidate,

    // Voice channels (persistent, TS3-style — see docs/architecture/voice-architecture.md §2)
    #[serde(rename = "voice.channel.created")]
    VoiceChannelCreated,
    #[serde(rename = "voice.channel.deleted")]
    VoiceChannelDeleted,
    #[serde(rename = "voice.channel.member_joined")]
    VoiceChannelMemberJoined,
    #[serde(rename = "voice.channel.member_left")]
    VoiceChannelMemberLeft,
    #[serde(rename = "voice.channel.member_updated")]
    VoiceChannelMemberUpdated,
    #[serde(rename = "server.deleted")]
    ServerDeleted,

    // Notifications (Phase 5 — mentions, direct messages, missed calls)
    #[serde(rename = "notification.created")]
    NotificationCreated,
}

impl Envelope {
    pub fn new(event_type: EventType, sender_id: Option<Id>, payload: Value) -> Self {
        Self {
            event_id: namphar_vc_common::new_id(),
            event_type,
            sender_id,
            timestamp: OffsetDateTime::now_utc(),
            conversation_id: None,
            room_id: None,
            payload,
        }
    }

    pub fn with_conversation(mut self, conversation_id: Id) -> Self {
        self.conversation_id = Some(conversation_id);
        self
    }

    pub fn with_room(mut self, room_id: Id) -> Self {
        self.room_id = Some(room_id);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_type_serializes_to_spec_string() {
        let json = serde_json::to_string(&EventType::MessageCreated).unwrap();
        assert_eq!(json, "\"message.created\"");
    }

    #[test]
    fn envelope_roundtrips_through_json() {
        let envelope = Envelope::new(EventType::ConnectionHeartbeat, None, serde_json::json!({}));
        let json = serde_json::to_string(&envelope).unwrap();
        let back: Envelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back.event_type, EventType::ConnectionHeartbeat);
    }
}
