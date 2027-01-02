use std::net::Ipv4Addr;

use crate::install::server_address::{Choice, choose};

const PUBLIC: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 5);
const OTHER_PUBLIC: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
const PRIVATE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 5);
const SHARED: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 5);

mod option {
    use super::*;

    #[test]
    fn is_used_first() {
        let choice = choose(
            Some(PUBLIC),
            Some("198.51.100.7"),
            Some(OTHER_PUBLIC),
            |_| true,
        );

        assert_eq!(choice, Choice::Use(PUBLIC));
    }
}

mod saved_address {
    use super::*;

    #[test]
    fn is_kept() {
        for saved in ["203.0.113.5", "\"203.0.113.5\"", "203.0.113.5\r"] {
            for own in [None, Some(PRIVATE), Some(PUBLIC)] {
                let choice = choose(None, Some(saved), own, |address| Some(address) == own);

                assert_eq!(choice, Choice::Use(PUBLIC), "{saved:?} {own:?}");
            }
        }
    }

    #[test]
    fn is_kept_for_second_address() {
        let choice = choose(None, Some("203.0.113.5"), Some(OTHER_PUBLIC), |address| {
            [PUBLIC, OTHER_PUBLIC].contains(&address)
        });

        assert_eq!(choice, Choice::Use(PUBLIC));
    }
}

mod wrong_quotes {
    use super::*;

    #[test]
    fn ask() {
        // systemd reads these values with the space or together with the next line
        for saved in ["\" 203.0.113.5\"", "\"203.0.113.5", "'203.0.113.5\""] {
            assert_eq!(
                choose(None, Some(saved), None, |_| false),
                Choice::Ask,
                "{saved}"
            );
        }
    }
}

mod moved_server {
    use super::*;

    #[test]
    fn asks_with_new_address() {
        let choice = choose(None, Some("203.0.113.5"), Some(OTHER_PUBLIC), |address| {
            address == OTHER_PUBLIC
        });

        assert_eq!(
            choice,
            Choice::AskAgain {
                old: PUBLIC,
                new: OTHER_PUBLIC
            }
        );
    }
}

mod public_address {
    use super::*;

    #[test]
    fn is_used() {
        for saved in [None, Some(""), Some("10.0.0.5"), Some("example.com")] {
            let choice = choose(None, saved, Some(PUBLIC), |_| false);

            assert_eq!(choice, Choice::Use(PUBLIC), "{saved:?}");
        }
    }
}

mod private_address {
    use super::*;

    #[test]
    fn asks() {
        for own in [None, Some(PRIVATE), Some(SHARED)] {
            let choice = choose(None, None, own, |address| Some(address) == own);

            assert_eq!(choice, Choice::Ask, "{own:?}");
        }
    }
}
