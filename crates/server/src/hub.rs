//! The live WebSocket connections of this process: who is online, which of
//! their connections are idle, and where events for a user go.

use super::*;
use serde_json::Value;
use tokio::sync::mpsc;

/// Identifies one connection of a user.
pub(crate) type ConnId = u64;

/// How many frames may wait for one connection. A client that stops reading
/// fills it; the hub then drops that connection (its socket task sees the
/// queue end and closes) instead of buffering without limit.
const QUEUE: usize = 1024;

#[derive(Clone, Default)]
pub(crate) struct Hub {
    inner: Arc<Mutex<Connections>>,
}

#[derive(Default)]
struct Connections {
    next_id: ConnId,
    users: HashMap<i64, Vec<Entry>>,
}

struct Entry {
    id: ConnId,
    queue: mpsc::Sender<String>,
    idle: bool,
}

impl Hub {
    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Adds a (not idle) connection of `user_id` unless the user already has
    /// `max`; its events arrive on the receiver as JSON text.
    pub(crate) fn try_register(
        &self,
        user_id: i64,
        max: usize,
    ) -> Option<(ConnId, mpsc::Receiver<String>)> {
        let mut connections = self.lock();
        if connections.users.get(&user_id).map_or(0, Vec::len) >= max {
            return None;
        }
        let (queue, receiver) = mpsc::channel(QUEUE);
        connections.next_id += 1;
        let id = connections.next_id;
        connections.users.entry(user_id).or_default().push(Entry {
            id,
            queue,
            idle: false,
        });
        Some((id, receiver))
    }

    /// Removes a connection (also one the hub already dropped); true when
    /// the user has no connection left.
    pub(crate) fn unregister(&self, user_id: i64, conn: ConnId) -> bool {
        let mut connections = self.lock();
        if let Some(entries) = connections.users.get_mut(&user_id) {
            entries.retain(|entry| entry.id != conn);
            if entries.is_empty() {
                connections.users.remove(&user_id);
            }
        }
        !connections.users.contains_key(&user_id)
    }

    /// Sends `event` to every connection of the user.
    pub(crate) fn send_user(&self, user_id: i64, event: &Value) {
        self.send(user_id, None, event);
    }

    /// Sends `event` to one connection of the user.
    pub(crate) fn send_conn(&self, user_id: i64, conn: ConnId, event: &Value) {
        let text = event.to_string();
        let mut connections = self.lock();
        let Some(entries) = connections.users.get_mut(&user_id) else {
            return;
        };
        entries.retain(|entry| entry.id != conn || entry.queue.try_send(text.clone()).is_ok());
        if entries.is_empty() {
            connections.users.remove(&user_id);
        }
    }

    /// Sends `event` to every connection of the user but `except`.
    pub(crate) fn send_user_except(&self, user_id: i64, except: ConnId, event: &Value) {
        self.send(user_id, Some(except), event);
    }

    fn send(&self, user_id: i64, except: Option<ConnId>, event: &Value) {
        let text = event.to_string();
        let mut connections = self.lock();
        let Some(entries) = connections.users.get_mut(&user_id) else {
            return;
        };
        // A full queue or a gone receiver ends the connection.
        entries
            .retain(|entry| Some(entry.id) == except || entry.queue.try_send(text.clone()).is_ok());
        if entries.is_empty() {
            connections.users.remove(&user_id);
        }
    }

    /// How many connections the user has.
    #[cfg(test)]
    pub(crate) fn connection_count(&self, user_id: i64) -> usize {
        self.lock().users.get(&user_id).map_or(0, Vec::len)
    }

    pub(crate) fn is_online(&self, user_id: i64) -> bool {
        self.lock().users.contains_key(&user_id)
    }

    /// Sets the idle flag of one connection.
    pub(crate) fn set_idle(&self, user_id: i64, conn: ConnId, idle: bool) {
        if let Some(entry) = self
            .lock()
            .users
            .get_mut(&user_id)
            .and_then(|entries| entries.iter_mut().find(|entry| entry.id == conn))
        {
            entry.idle = idle;
        }
    }

    /// True when the user has a connection and every one of them is idle.
    pub(crate) fn is_idle(&self, user_id: i64) -> bool {
        self.lock()
            .users
            .get(&user_id)
            .is_some_and(|entries| entries.iter().all(|entry| entry.idle))
    }
}
