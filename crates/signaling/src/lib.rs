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

use namphar_vc_common::Id;
use namphar_vc_protocol::ws::Envelope;
use tokio::sync::{RwLock, mpsc};

#[derive(Debug, thiserror::Error)]
pub enum SignalingError {
    #[error("P2P call signaling relay is not yet implemented (Phase 3)")]
    RelayNotImplemented,
}

struct Connection {
    connection_id: Id,
    sender: mpsc::UnboundedSender<Envelope>,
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

    /// Registers a new connection for `user_id` and returns its unique
    /// `connection_id` plus the receiving half of its outbound channel — the
    /// caller (the WS handler) forwards every item from this channel onto
    /// the actual socket.
    pub async fn register(&self, user_id: Id) -> (Id, mpsc::UnboundedReceiver<Envelope>) {
        let connection_id = namphar_vc_common::new_id();
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut connections = self.connections.write().await;
        connections.entry(user_id).or_default().push(Connection {
            connection_id,
            sender,
        });
        (connection_id, receiver)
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

        let (_id_a, mut rx_a) = registry.register(user_id).await;
        let (_id_b, mut rx_b) = registry.register(user_id).await;

        registry.send_to_user(user_id, test_envelope()).await;

        assert!(rx_a.try_recv().is_ok());
        assert!(rx_b.try_recv().is_ok());
    }

    #[tokio::test]
    async fn unregister_stops_further_delivery_to_that_connection() {
        let registry = ConnectionRegistry::new();
        let user_id = namphar_vc_common::new_id();

        let (conn_id, mut rx) = registry.register(user_id).await;
        registry.unregister(user_id, conn_id).await;

        registry.send_to_user(user_id, test_envelope()).await;

        assert!(rx.try_recv().is_err());
        assert!(!registry.is_online(user_id).await);
    }

    #[tokio::test]
    async fn send_to_users_only_reaches_listed_recipients() {
        let registry = ConnectionRegistry::new();
        let user_a = namphar_vc_common::new_id();
        let user_b = namphar_vc_common::new_id();

        let (_id, mut rx_a) = registry.register(user_a).await;
        let (_id, mut rx_b) = registry.register(user_b).await;

        registry.send_to_users(&[user_a], test_envelope()).await;

        assert!(rx_a.try_recv().is_ok());
        assert!(rx_b.try_recv().is_err());
    }
}
