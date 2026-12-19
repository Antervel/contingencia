// Sessions (ticket E4-10, step 4): kept in memory on the server, lost
// when the service restarts (the administrator logs in again). A new
// identifier at every login (no fixation), an absolute and an idle
// limit, a per-session token for state-changing requests.

use rand::RngCore;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The cookie that carries the session identifier.
pub const SESSION_COOKIE: &str = "contingency_session";

/// One session.
#[derive(Debug, Clone)]
pub struct Session {
    /// The token every state-changing request must carry.
    pub csrf: String,
    created: Instant,
    last_seen: Instant,
}

/// The session store.
pub struct Sessions {
    sessions: Mutex<HashMap<String, Session>>,
    absolute: Duration,
    idle: Duration,
}

/// A random value from the secure source, as 64 hex digits (256 bits).
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

impl Sessions {
    pub fn new(absolute: Duration, idle: Duration) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            absolute,
            idle,
        }
    }

    /// Start a new session: a new identifier and a new token.
    pub fn create(&self) -> (String, Session) {
        let id = random_token();
        let now = Instant::now();
        let session = Session {
            csrf: random_token(),
            created: now,
            last_seen: now,
        };
        self.lock().insert(id.clone(), session.clone());
        (id, session)
    }

    /// The live session for an identifier; an expired one is removed.
    /// A use refreshes the idle limit.
    pub fn get(&self, id: &str) -> Option<Session> {
        let mut sessions = self.lock();
        let now = Instant::now();
        let session = sessions.get_mut(id)?;
        if now.duration_since(session.created) > self.absolute
            || now.duration_since(session.last_seen) > self.idle
        {
            sessions.remove(id);
            return None;
        }
        session.last_seen = now;
        Some(session.clone())
    }

    /// End a session.
    pub fn destroy(&self, id: &str) {
        self.lock().remove(id);
    }

    /// End every session but one (a changed administrator password,
    /// ticket E4-11).
    pub fn destroy_all_except(&self, keep: &str) {
        self.lock().retain(|id, _| id == keep);
    }

    /// A short marker of a session for the request log: never the
    /// identifier itself.
    pub fn marker(id: &str) -> String {
        let hash = crate::apply::journal::state_id(id, "session");
        hash[..6].to_string()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_session_gets_new_values() {
        let sessions = Sessions::new(Duration::from_secs(60), Duration::from_secs(60));
        let (a, sa) = sessions.create();
        let (b, sb) = sessions.create();
        assert_ne!(a, b);
        assert_ne!(sa.csrf, sb.csrf);
        assert_eq!(a.len(), 64);
        assert!(sessions.get(&a).is_some());
    }

    #[test]
    fn a_destroyed_session_cannot_be_used_again() {
        let sessions = Sessions::new(Duration::from_secs(60), Duration::from_secs(60));
        let (id, _) = sessions.create();
        sessions.destroy(&id);
        assert!(sessions.get(&id).is_none());
    }

    #[test]
    fn the_idle_and_the_absolute_limits_end_a_session() {
        let idle = Sessions::new(Duration::from_secs(60), Duration::from_millis(30));
        let (id, _) = idle.create();
        std::thread::sleep(Duration::from_millis(60));
        assert!(idle.get(&id).is_none());

        let absolute = Sessions::new(Duration::from_millis(80), Duration::from_secs(60));
        let (id, _) = absolute.create();
        std::thread::sleep(Duration::from_millis(50));
        assert!(absolute.get(&id).is_some(), "a use within the limits");
        std::thread::sleep(Duration::from_millis(50));
        assert!(absolute.get(&id).is_none(), "past the absolute limit");
    }

    #[test]
    fn other_sessions_end_on_a_password_change() {
        let sessions = Sessions::new(Duration::from_secs(60), Duration::from_secs(60));
        let (keep, _) = sessions.create();
        let (other, _) = sessions.create();
        sessions.destroy_all_except(&keep);
        assert!(sessions.get(&keep).is_some());
        assert!(sessions.get(&other).is_none());
    }

    #[test]
    fn the_log_marker_is_not_the_identifier() {
        let (id, _) = Sessions::new(Duration::from_secs(1), Duration::from_secs(1)).create();
        let marker = Sessions::marker(&id);
        assert_eq!(marker.len(), 6);
        assert_ne!(
            marker,
            id[..6],
            "the marker is a hash, not a part of the identifier"
        );
    }
}
