//! The WebSocket gateway: connection lifecycle (registration/teardown) and
//! fan-out of `namphar_vc_protocol::ws::Envelope` frames to a user's currently
//! open sockets.
//!
//! This crate decides *how* an event reaches the right open connections; it
//! does not decide *what* an event means (that's `messaging`, and later
//! `voice`) — see `docs/architecture/system-design.md` §2. The actual Axum
//! WebSocket upgrade handler lives in `services/api-server` and bridges an
//! individual socket to this registry.
//!
//! **Status:** the generic connection registry and fan-out mechanics below
//! are implemented in Phase 2. Relaying WebRTC SDP/ICE payloads between call
//! participants (`webrtc.offer`/`answer`/`ice_candidate`) is Phase 3 work and
//! is not yet built — only the wire shapes exist so far, in
//! `namphar_vc_protocol::ws::EventType`.
//!
//! A single-instance deployment fans events out in-process via this
//! registry; cross-instance fan-out (Redis pub/sub, for horizontally scaled
//! hosted deployments) is not yet implemented — see `docs/roadmap.md` and the
//! known-limitations note in the Phase 2 milestone report.

use std::collections::HashMap;
use std::sync::Arc;

use namphar_vc_common::Id;
use namphar_vc_protocol::ws::Envelope;
use tokio::sync::{Notify, RwLock, mpsc};

#[derive(Debug, thiserror::Error)]
pub enum SignalingError {
    #[error("P2P call signaling relay is not yet implemented (Phase 3)")]
    RelayNotImplemented,
}

struct Connection {
    connection_id: Id,
    /// The login session (`user_sessions.id`, from the access token's `sid`
    /// claim) this connection authenticated with — lets a single-session
    /// revocation (`POST /auth/logout` without `all_devices`) target only
    /// this connection, distinct from `disconnect_user`'s every-connection
    /// sweep for `all_devices: true` (`docs/security/security-model.md` §3.1,
    /// §5).
    session_id: Id,
    sender: mpsc::UnboundedSender<Envelope>,
    /// Signaled to force this connection's read loop to exit promptly on
    /// revocation, independent of client traffic — see `disconnect_session`/
    /// `disconnect_user` below.
    shutdown: Arc<Notify>,
}

/// Handle returned by [`ConnectionRegistry::register`]: everything the WS
/// handler needs to drive one connection's lifecycle.
pub struct RegisteredConnection {
    pub connection_id: Id,
    pub receiver: mpsc::UnboundedReceiver<Envelope>,
    pub shutdown: Arc<Notify>,
}

/// Tracks every currently-open, authenticated WebSocket connection, keyed by
/// user. A user may hold more than one open connection at a time (one per
/// device/tab); every send fans out to all of them.
#[derive(Default)]
pub struct ConnectionRegistry {
    connections: RwLock<HashMap<Id, Vec<Connection>>>,
}

impl ConnectionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new connection for `user_id`/`session_id` and returns its
    /// unique `connection_id`, the receiving half of its outbound channel —
    /// the caller (the WS handler) forwards every item from this channel
    /// onto the actual socket — and a `shutdown` handle the handler must
    /// race its read loop against (`Notify::notified()`) to honor a prompt
    /// disconnect.
    pub async fn register(&self, user_id: Id, session_id: Id) -> RegisteredConnection {
        let connection_id = namphar_vc_common::new_id();
        let (sender, receiver) = mpsc::unbounded_channel();
        let shutdown = Arc::new(Notify::new());
        let mut connections = self.connections.write().await;
        connections.entry(user_id).or_default().push(Connection {
            connection_id,
            session_id,
            sender,
            shutdown: shutdown.clone(),
        });
        RegisteredConnection {
            connection_id,
            receiver,
            shutdown,
        }
    }

    /// Removes one connection. Safe to call even if it was already removed
    /// (e.g. the channel's receiver was dropped first).
    pub async fn unregister(&self, user_id: Id, connection_id: Id) {
        let mut connections = self.connections.write().await;
        if let Some(entries) = connections.get_mut(&user_id) {
            entries.retain(|c| c.connection_id != connection_id);
            if entries.is_empty() {
                connections.remove(&user_id);
            }
        }
    }

    /// Sends `envelope` to every open connection belonging to `user_id`.
    /// Silently drops sends to a connection whose receiver has already gone
    /// away (its unregister will follow once the handler notices).
    pub async fn send_to_user(&self, user_id: Id, envelope: Envelope) {
        let connections = self.connections.read().await;
        if let Some(entries) = connections.get(&user_id) {
            for entry in entries {
                let _ = entry.sender.send(envelope.clone());
            }
        }
    }

    /// Sends `envelope` to every open connection of every user in
    /// `user_ids` — the common case for conversation fan-out (all members
    /// except, usually, the sender).
    pub async fn send_to_users(&self, user_ids: &[Id], envelope: Envelope) {
        let connections = self.connections.read().await;
        for user_id in user_ids {
            if let Some(entries) = connections.get(user_id) {
                for entry in entries {
                    let _ = entry.sender.send(envelope.clone());
                }
            }
        }
    }

    pub async fn is_online(&self, user_id: Id) -> bool {
        self.connections.read().await.contains_key(&user_id)
    }

    /// Forces every open connection authenticated with `session_id` to exit
    /// promptly — a single-session revocation (`POST /auth/logout` without
    /// `all_devices`, or refresh-token reuse detection,
    /// `docs/security/security-model.md` §3.1). Does not itself unregister
    /// the connection; the WS handler's read loop does that on its way out
    /// once it observes the shutdown signal, same as any other disconnect.
    pub async fn disconnect_session(&self, user_id: Id, session_id: Id) {
        let connections = self.connections.read().await;
        if let Some(entries) = connections.get(&user_id) {
            for entry in entries.iter().filter(|c| c.session_id == session_id) {
                entry.shutdown.notify_waiters();
            }
        }
    }

    /// Forces every open connection belonging to `user_id`, across every
    /// session/device, to exit promptly — "log out everywhere"
    /// (`POST /auth/logout` with `all_devices: true`).
    pub async fn disconnect_user(&self, user_id: Id) {
        let connections = self.connections.read().await;
        if let Some(entries) = connections.get(&user_id) {
            for entry in entries {
                entry.shutdown.notify_waiters();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_envelope() -> Envelope {
        Envelope::new(
            namphar_vc_protocol::ws::EventType::ConnectionHeartbeat,
            None,
            json!({}),
        )
    }

    #[tokio::test]
    async fn send_to_user_fans_out_to_all_of_that_users_connections() {
        let registry = ConnectionRegistry::new();
        let user_id = namphar_vc_common::new_id();
        let session_id = namphar_vc_common::new_id();

        let mut a = registry.register(user_id, session_id).await;
        let mut b = registry.register(user_id, session_id).await;

        registry.send_to_user(user_id, test_envelope()).await;

        assert!(a.receiver.try_recv().is_ok());
        assert!(b.receiver.try_recv().is_ok());
    }

    #[tokio::test]
    async fn unregister_stops_further_delivery_to_that_connection() {
        let registry = ConnectionRegistry::new();
        let user_id = namphar_vc_common::new_id();
        let session_id = namphar_vc_common::new_id();

        let conn = registry.register(user_id, session_id).await;
        registry.unregister(user_id, conn.connection_id).await;

        registry.send_to_user(user_id, test_envelope()).await;

        let mut receiver = conn.receiver;
        assert!(receiver.try_recv().is_err());
        assert!(!registry.is_online(user_id).await);
    }

    #[tokio::test]
    async fn send_to_users_only_reaches_listed_recipients() {
        let registry = ConnectionRegistry::new();
        let user_a = namphar_vc_common::new_id();
        let user_b = namphar_vc_common::new_id();
        let session_id = namphar_vc_common::new_id();

        let mut a = registry.register(user_a, session_id).await;
        let mut b = registry.register(user_b, session_id).await;

        registry.send_to_users(&[user_a], test_envelope()).await;

        assert!(a.receiver.try_recv().is_ok());
        assert!(b.receiver.try_recv().is_err());
    }

    /// `Notify::notify_waiters` only wakes tasks already parked on
    /// `.notified().await` at the moment it's called (no stored permit for a
    /// not-yet-awaited call, unlike `notify_one`) — mirroring how the real WS
    /// handler's read loop is always parked in `select!` on this future, so
    /// spawn a task per connection to actually park on it before asserting.
    async fn was_notified(shutdown: std::sync::Arc<tokio::sync::Notify>) -> bool {
        tokio::time::timeout(std::time::Duration::from_millis(200), shutdown.notified())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn disconnect_session_notifies_only_that_sessions_connections() {
        let registry = ConnectionRegistry::new();
        let user_id = namphar_vc_common::new_id();
        let session_a = namphar_vc_common::new_id();
        let session_b = namphar_vc_common::new_id();

        let conn_a = registry.register(user_id, session_a).await;
        let conn_b = registry.register(user_id, session_b).await;

        let task_a = tokio::spawn(was_notified(conn_a.shutdown));
        let task_b = tokio::spawn(was_notified(conn_b.shutdown));
        tokio::task::yield_now().await;

        registry.disconnect_session(user_id, session_a).await;

        assert!(task_a.await.unwrap(), "session a should be notified");
        assert!(!task_b.await.unwrap(), "session b should not be notified");
    }

    #[tokio::test]
    async fn disconnect_user_notifies_every_session() {
        let registry = ConnectionRegistry::new();
        let user_id = namphar_vc_common::new_id();
        let session_a = namphar_vc_common::new_id();
        let session_b = namphar_vc_common::new_id();

        let conn_a = registry.register(user_id, session_a).await;
        let conn_b = registry.register(user_id, session_b).await;

        let task_a = tokio::spawn(was_notified(conn_a.shutdown));
        let task_b = tokio::spawn(was_notified(conn_b.shutdown));
        tokio::task::yield_now().await;

        registry.disconnect_user(user_id).await;

        assert!(task_a.await.unwrap(), "session a should be notified");
        assert!(task_b.await.unwrap(), "session b should be notified");
    }
}
