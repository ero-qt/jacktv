use std::{
    net::{IpAddr, Ipv4Addr},
    thread,
    time::Duration,
};

use tokio::time::advance;

use crate::login_tries::LoginTries;

const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const OTHER_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
const MINUTE: Duration = Duration::from_mins(1);

fn start_tries(tries: &LoginTries, count: usize) {
    for _ in 0..count {
        tries.start(ADDRESS).unwrap();
    }
}

mod ten_tries {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn last_15_minutes() {
        let tries = LoginTries::default();
        start_tries(&tries, 10);

        assert_eq!(tries.start(ADDRESS), Err(15 * MINUTE));

        advance(15 * MINUTE - Duration::from_millis(1)).await;
        assert_eq!(tries.start(ADDRESS), Err(Duration::from_millis(1)));

        advance(Duration::from_millis(1)).await;
        assert!(tries.start(ADDRESS).is_ok());
    }
}

mod oldest_expired {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn allows_1_try() {
        let tries = LoginTries::default();
        start_tries(&tries, 1);
        advance(5 * MINUTE).await;
        start_tries(&tries, 9);

        advance(10 * MINUTE).await;

        assert!(tries.start(ADDRESS).is_ok());
        assert_eq!(tries.start(ADDRESS), Err(5 * MINUTE));
    }
}

mod taken_back_try {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn does_not_count() {
        let tries = LoginTries::default();
        start_tries(&tries, 9);
        let last = tries.start(ADDRESS).unwrap();

        tries.take_back(last);

        assert!(tries.start(ADDRESS).is_ok());
        assert!(tries.start(ADDRESS).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_tries_at_same_time() {
        let tries = LoginTries::default();
        let other = tries.start(OTHER_ADDRESS).unwrap();
        start_tries(&tries, 10);

        tries.take_back(other);

        assert!(tries.start(ADDRESS).is_err());
    }
}

mod tries_at_once {
    use super::*;

    #[test]
    fn allow_only_10() {
        let tries = LoginTries::default();

        let allowed: usize = thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| (0..10).filter(|_| tries.start(ADDRESS).is_ok()).count()))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .sum()
        });

        assert_eq!(allowed, 10);
    }
}

mod expired_try_taken_back {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_newer_tries() {
        let tries = LoginTries::default();
        let expired = tries.start(ADDRESS).unwrap();
        advance(15 * MINUTE).await;
        start_tries(&tries, 10);

        tries.take_back(expired);

        assert!(tries.start(ADDRESS).is_err());
    }
}

mod expired_tries {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn are_removed() {
        let tries = LoginTries::default();
        start_tries(&tries, 10);
        advance(15 * MINUTE).await;

        let other = tries.start(OTHER_ADDRESS).unwrap();

        assert_eq!(*tries.tries.lock().unwrap(), [other]);
    }
}
