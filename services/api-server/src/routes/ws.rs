//! The `/ws` gateway: authenticates an incoming WebSocket connection,
//! registers it with `namphar_vc_signaling::ConnectionRegistry`, replays any
//! missed events on reconnect, and dispatches inbound frames (typing,
//! delivery/read receipts, WebRTC signaling relay) per
//! `docs/api/websocket-events.md`.
//!
//! Live message fan-out for `message.created`, and all call lifecycle
//! events (`call.incoming`/`accepted`/`rejected`/`ended`), happen from their
//! respective REST handlers (`routes/conversations.rs`, `routes/voice.rs`)
//! right after persisting — see `docs/architecture/system-design.md` §3: the
//! write path is REST, the real-time push is WebSocket-only. The one
//! exception is `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate`, which
//! are purely WS-native (no REST equivalent) and are relayed directly here.

use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use namphar_vc_common::Id;
use namphar_vc_core::AppState;
use namphar_vc_protocol::ws::{Envelope, EventType};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const HEARTBEAT_INTERVAL_MS: u64 = 30_000;
const READ_IDLE_TIMEOUT: Duration = Duration::from_millis(HEARTBEAT_INTERVAL_MS * 3);
/// Cap on how many missed events a reconnecting client is replayed
/// event-by-event before the server tells it to fall back to REST catch-up
/// instead (`docs/api/websocket-events.md` §7.4).
const CATCH_UP_LIMIT: u32 = 200;
/// Bound on `webrtc.*` payloads (`docs/api/websocket-events.md` §5: "the
/// signaling channel [must not be] abused as a generic data channel"). SDP
/// blobs and ICE candidate strings are both well under this in practice.
const WEBRTC_PAYLOAD_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct WsConnectQuery {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub resume_cursor: Option<String>,
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Query(query): Query<WsConnectQuery>,
) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state, query))
}

async fn handle_socket(socket: WebSocket, state: AppState, query: WsConnectQuery) {
    let (mut sink, mut stream) = socket.split();

    let claims = match query.token.as_deref().and_then(|token| {
        namphar_vc_security::jwt::verify_access_token(&state.jwt_keys, token).ok()
    }) {
        Some(claims) => claims,
        None => {
            // Per docs/api/websocket-events.md §1: never silently drop an
            // unauthenticated socket — always explain why, then close.
            let error = Envelope::new(
                EventType::ConnectionError,
                None,
                json!({
                    "code": "unauthenticated",
                    "message": "missing, invalid, or expired access token",
                }),
            );
            let _ = send_envelope(&mut sink, &error).await;
            let _ = sink.close().await;
            return;
        }
    };
    let user_id = claims.sub;

    // Same revocation check as the REST `AuthUser` extractor
    // (`services/api-server/src/extractors.rs`): a signature-valid,
    // unexpired JWT alone doesn't reflect a logout/reuse-detection revoke
    // (`docs/security/security-model.md` §3.1) — a revoked session must not
    // be able to open a *new* WS connection, even if its access token has
    // not yet naturally expired.
    let session_active = namphar_vc_database::repositories::SessionRepository::new(&state.pool)
        .is_active(claims.sid)
        .await
        .unwrap_or(false);
    if !session_active {
        let error = Envelope::new(
            EventType::ConnectionError,
            None,
            json!({
                "code": "session_revoked",
                "message": "this session has been revoked; please log in again",
            }),
        );
        let _ = send_envelope(&mut sink, &error).await;
        let _ = sink.close().await;
        return;
    }

    let registered = state.connections.register(user_id, claims.sid).await;
    let connection_id = registered.connection_id;
    let mut outbound_rx = registered.receiver;
    let shutdown = registered.shutdown;

    let established = Envelope::new(
        EventType::ConnectionEstablished,
        None,
        json!({
            "session_id": claims.sid,
            "heartbeat_interval_ms": HEARTBEAT_INTERVAL_MS,
            "resume_cursor": encode_cursor(OffsetDateTime::now_utc()),
        }),
    );
    if send_envelope(&mut sink, &established).await.is_err() {
        state.connections.unregister(user_id, connection_id).await;
        return;
    }

    if let Some(since) = query.resume_cursor.as_deref().and_then(decode_cursor) {
        replay_catch_up(&state, user_id, since, &mut sink).await;
    }

    let writer = tokio::spawn(async move {
        while let Some(envelope) = outbound_rx.recv().await {
            if send_envelope(&mut sink, &envelope).await.is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            // Raced alongside the read below so a revoked session's socket
            // closes promptly regardless of whether the client is otherwise
            // idle or chatty (`disconnect_session`/`disconnect_user`,
            // `docs/security/security-model.md` §3.1) — not just on its next
            // read timeout.
            _ = shutdown.notified() => break,
            result = tokio::time::timeout(READ_IDLE_TIMEOUT, stream.next()) => {
                match result {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        if let Ok(envelope) = serde_json::from_str::<Envelope>(text.as_str()) {
                            handle_inbound(&state, user_id, envelope).await;
                        }
                    }
                    Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
                    Ok(Some(Ok(_))) => {}
                    Ok(Some(Err(_))) | Err(_) => break,
                }
            }
        }
    }

    writer.abort();
    state.connections.unregister(user_id, connection_id).await;
}

async fn send_envelope(
    sink: &mut SplitSink<WebSocket, Message>,
    envelope: &Envelope,
) -> Result<(), ()> {
    let text = serde_json::to_string(envelope).map_err(|_| ())?;
    sink.send(Message::Text(text.into())).await.map_err(|_| ())
}

fn encode_cursor(timestamp: OffsetDateTime) -> String {
    timestamp.format(&Rfc3339).unwrap_or_default()
}

fn decode_cursor(raw: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(raw, &Rfc3339).ok()
}

async fn replay_catch_up(
    state: &AppState,
    user_id: Id,
    since: OffsetDateTime,
    sink: &mut SplitSink<WebSocket, Message>,
) {
    match namphar_vc_messaging::catch_up(&state.pool, user_id, since, CATCH_UP_LIMIT).await {
        Ok((messages, truncated)) => {
            for message in messages {
                let envelope = Envelope::new(
                    EventType::MessageCreated,
                    message.sender_id,
                    json!({
                        "id": message.id,
                        "author_id": message.sender_id,
                        "body": message.body,
                        "is_edited": message.is_edited,
                        "attachments": [],
                        "created_at": namphar_vc_protocol::rfc3339(message.created_at),
                    }),
                )
                .with_conversation(message.conversation_id);
                if send_envelope(sink, &envelope).await.is_err() {
                    return;
                }
            }
            if truncated {
                let resync = Envelope::new(
                    EventType::ConnectionError,
                    None,
                    json!({
                        "code": "resync_required",
                        "message": "too many events since last connection; refetch conversations via REST",
                    }),
                );
                let _ = send_envelope(sink, &resync).await;
            }
        }
        Err(err) => {
            tracing::error!(error = %err, "WS reconnect catch-up query failed");
        }
    }
}

async fn handle_inbound(state: &AppState, user_id: Id, envelope: Envelope) {
    match envelope.event_type {
        EventType::ConnectionHeartbeat => {}
        EventType::MessageTyping => handle_typing(state, user_id, envelope).await,
        EventType::MessageDelivered => handle_receipt(state, user_id, envelope, "delivered").await,
        EventType::MessageRead => handle_receipt(state, user_id, envelope, "read").await,
        EventType::WebrtcOffer | EventType::WebrtcAnswer | EventType::WebrtcIceCandidate => {
            handle_webrtc_relay(state, user_id, envelope).await
        }
        EventType::VoiceChannelMemberUpdated => {
            handle_voice_member_update(state, user_id, envelope).await
        }
        other => {
            tracing::debug!(event_type = ?other, "ignoring inbound event type not yet implemented");
        }
    }
}

async fn handle_typing(state: &AppState, user_id: Id, envelope: Envelope) {
    let Some(conversation_id) = envelope.conversation_id else {
        return;
    };
    let Ok(true) = namphar_vc_messaging::is_member(&state.pool, conversation_id, user_id).await
    else {
        return;
    };
    let Ok(member_ids) = namphar_vc_messaging::member_ids(&state.pool, conversation_id).await
    else {
        return;
    };
    let recipients: Vec<Id> = member_ids.into_iter().filter(|id| *id != user_id).collect();

    let outbound = Envelope::new(EventType::MessageTyping, Some(user_id), envelope.payload)
        .with_conversation(conversation_id);
    state.connections.send_to_users(&recipients, outbound).await;
}

/// Relays an opaque `webrtc.offer`/`webrtc.answer`/`webrtc.ice_candidate`
/// frame to the other participant of `call_id` (carried in the envelope's
/// `room_id`, per `docs/api/websocket-events.md` §4.5), after re-checking
/// authorization per-event rather than trusting the connection alone (§5).
/// The backend never inspects `sdp`/`candidate` beyond this size check.
async fn handle_webrtc_relay(state: &AppState, user_id: Id, envelope: Envelope) {
    let Some(call_id) = envelope.room_id else {
        return;
    };

    if envelope.payload.to_string().len() > WEBRTC_PAYLOAD_MAX_BYTES {
        let error = Envelope::new(
            EventType::ConnectionError,
            None,
            json!({
                "code": "payload_too_large",
                "message": "webrtc signaling payload exceeds the size limit",
            }),
        );
        state.connections.send_to_user(user_id, error).await;
        return;
    }

    let Some(recipient) = namphar_vc_voice::relay_target(&state.pool, call_id, user_id).await
    else {
        return;
    };

    let outbound =
        Envelope::new(envelope.event_type, Some(user_id), envelope.payload).with_room(call_id);
    state.connections.send_to_user(recipient, outbound).await;
}

/// Client-reported mute/speaking-state change for a voice channel the
/// sender is currently in — WS-native like `message.typing` and the
/// `webrtc.*` relay, since there's no REST endpoint for this ephemeral state
/// (`docs/api/websocket-events.md` §4.6). Broadcast to every member of the
/// owning server, not just the channel's occupants, same as
/// `member_joined`/`member_left`.
async fn handle_voice_member_update(state: &AppState, user_id: Id, envelope: Envelope) {
    let Some(channel_id) = envelope.room_id else {
        return;
    };
    let is_muted = envelope.payload.get("is_muted").and_then(|v| v.as_bool());
    let is_speaking = envelope
        .payload
        .get("is_speaking")
        .and_then(|v| v.as_bool());
    if is_muted.is_none() && is_speaking.is_none() {
        return;
    }

    let Ok(Some((member, server_id))) = namphar_vc_voice::update_member_state(
        &state.pool,
        channel_id,
        user_id,
        is_muted,
        is_speaking,
    )
    .await
    else {
        return;
    };

    let Ok(member_ids) = namphar_vc_voice::server_member_ids(&state.pool, server_id).await else {
        return;
    };

    let outbound = Envelope::new(
        EventType::VoiceChannelMemberUpdated,
        Some(user_id),
        json!({
            "user_id": member.user_id,
            "is_muted": member.is_muted,
            "is_speaking": member.is_speaking,
        }),
    )
    .with_room(channel_id);
    state.connections.send_to_users(&member_ids, outbound).await;
}

async fn handle_receipt(state: &AppState, user_id: Id, envelope: Envelope, status: &'static str) {
    let Some(message_id) = envelope
        .payload
        .get("message_id")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<Id>().ok())
    else {
        return;
    };

    let Ok(outcome) =
        namphar_vc_messaging::mark_receipt(&state.pool, message_id, user_id, status).await
    else {
        return;
    };

    let Some(author_id) = outcome.author_id else {
        return;
    };
    if author_id == user_id {
        return;
    }

    let event_type = if status == "read" {
        EventType::MessageRead
    } else {
        EventType::MessageDelivered
    };
    let outbound = Envelope::new(
        event_type,
        Some(user_id),
        json!({ "message_id": message_id, "user_id": user_id }),
    )
    .with_conversation(outcome.conversation_id);
    state.connections.send_to_user(author_id, outbound).await;
}
