use std::{
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    hex::{random_hex, sha256_hex},
    private_file,
};

/// Name of the file in the data folder that has all sessions.
pub const SESSIONS_FILE: &str = "sessions.json";

/// Time without a visit after which a session ends.
pub(crate) const SESSION_LENGTH: Duration = Duration::from_hours(30 * 24);

const VISIT_WRITE_INTERVAL: Duration = Duration::from_hours(24);

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Session {
    token_hash: String,
    /// The account's `id`.
    account: String,
    /// Seconds since 1970, up to `VISIT_WRITE_INTERVAL` before the real last visit.
    last_visit: u64,
}

impl Session {
    fn idle_time(&self, now: u64) -> Duration {
        // counts a visit in the future too because the session would otherwise last longer after
        // the system time is set back
        Duration::from_secs(now.abs_diff(self.last_visit))
    }
}

pub(crate) struct Visit {
    /// The account's `id`.
    pub(crate) account: String,
    /// Whether the end of the session moved.
    pub(crate) moved: bool,
}

pub(crate) struct Sessions {
    path: PathBuf,
    writing: Mutex<()>,
}

impl Sessions {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(SESSIONS_FILE),
            writing: Mutex::new(()),
        }
    }

    /// Starts a session and returns its token. The session of `replaced_token` ends.
    pub(crate) fn start(&self, account: &str, replaced_token: Option<&str>) -> io::Result<String> {
        let token = random_hex()?;
        let replaced_hash = replaced_token.map(sha256_hex);

        self.update(|sessions, now| {
            sessions.retain(|session| Some(&session.token_hash) != replaced_hash.as_ref());
            sessions.push(Session {
                token_hash: sha256_hex(&token),
                account: account.to_owned(),
                last_visit: now,
            });
        })?;

        Ok(token)
    }

    /// Finds the session of a token and moves its end.
    pub(crate) fn visit(&self, token: &str) -> io::Result<Option<Visit>> {
        let token_hash = sha256_hex(token);

        self.update(|sessions, now| {
            sessions
                .iter_mut()
                .find(|session| session.token_hash == token_hash)
                .map(|session| {
                    let moved = session.idle_time(now) >= VISIT_WRITE_INTERVAL;
                    if moved {
                        session.last_visit = now;
                    }

                    Visit {
                        account: session.account.clone(),
                        moved,
                    }
                })
        })
    }

    pub(crate) fn end(&self, token: &str) -> io::Result<()> {
        let token_hash = sha256_hex(token);

        self.update(|sessions, _| {
            sessions.retain(|session| session.token_hash != token_hash);
        })
    }

    /// Runs `change` on the sessions that haven't ended. Only writes the file if a session changed
    /// or ended.
    fn update<T>(&self, change: impl FnOnce(&mut Vec<Session>, u64) -> T) -> io::Result<T> {
        // runs 1 update at a time because 2 at once could undo each other
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let saved_sessions: Vec<Session> = private_file::read(&self.path)?;

        let mut sessions = saved_sessions.clone();
        sessions.retain(|session| session.idle_time(now) < SESSION_LENGTH);
        let result = change(&mut sessions, now);

        if sessions != saved_sessions {
            private_file::save(&self.path, &sessions)?;
        }

        Ok(result)
    }
}
