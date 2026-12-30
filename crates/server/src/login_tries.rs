use std::{
    net::{IpAddr, Ipv4Addr},
    str,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::http::HeaderMap;
use tokio::time::Instant;

const MAX_TRIES: usize = 10;
const TRY_LIFETIME: Duration = Duration::from_mins(15);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoginTry {
    address: IpAddr,
    start: Instant,
}

/// Counts the login tries of each address in the last 15 minutes.
#[derive(Default)]
pub(crate) struct LoginTries {
    /// Oldest try first.
    tries: Mutex<Vec<LoginTry>>,
}

impl LoginTries {
    /// Counts a new try. Returns the time until the next try is free if the address has used up all
    /// of its tries.
    pub(crate) fn start(&self, address: IpAddr) -> Result<LoginTry, Duration> {
        let mut tries = self.lock();
        let now = Instant::now();
        tries.retain(|login_try| now - login_try.start < TRY_LIFETIME);

        let mut address_tries = tries
            .iter()
            .filter(|login_try| login_try.address == address);
        if address_tries.clone().count() >= MAX_TRIES
            && let Some(oldest) = address_tries.next()
        {
            return Err(oldest.start + TRY_LIFETIME - now);
        }

        let login_try = LoginTry {
            address,
            start: now,
        };
        tries.push(login_try);
        Ok(login_try)
    }

    pub(crate) fn take_back(&self, login_try: LoginTry) {
        let mut tries = self.lock();

        if let Some(index) = tries.iter().position(|other| *other == login_try) {
            tries.remove(index);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<LoginTry>> {
        self.tries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Reads the last address in `X-Forwarded-For`, which Caddy sets. Returns `127.0.0.1` if it's
/// missing or invalid, so that all of these requests share 1 limit.
pub(crate) fn caller_address(headers: &HeaderMap) -> IpAddr {
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|header| header.as_bytes().rsplit(|byte| *byte == b',').next())
        .and_then(|address| str::from_utf8(address).ok())
        .and_then(|address| address.trim().parse().ok())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

#[cfg(test)]
mod tests {
    mod caller_address;
    mod limit;
}
