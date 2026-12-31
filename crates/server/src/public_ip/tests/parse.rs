use std::net::Ipv4Addr;

use crate::public_ip::parse_public_ip;

fn error_text(text: &str) -> String {
    parse_public_ip(text).unwrap_err().to_string()
}

mod public_address {
    use super::*;

    #[test]
    fn is_accepted() {
        for text in ["203.0.113.5", " 203.0.113.5 "] {
            assert_eq!(parse_public_ip(text), Ok(Ipv4Addr::new(203, 0, 113, 5)));
        }
    }
}

mod private_address {
    use super::*;

    #[test]
    fn is_rejected() {
        for text in ["10.0.0.5", "100.64.0.1", "127.0.0.1"] {
            assert_eq!(error_text(text), format!("'{text}' isn't a public address"));
        }
    }
}

mod reserved_address {
    use super::*;

    #[test]
    fn is_rejected() {
        for text in ["0.0.0.5", "224.0.0.1", "240.0.0.1", "255.255.255.0"] {
            assert_eq!(error_text(text), format!("'{text}' isn't a public address"));
        }
    }
}

mod private_range {
    use super::*;

    #[test]
    fn ends_at_neighbors() {
        for text in [
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "223.255.255.255",
        ] {
            assert!(parse_public_ip(text).is_ok(), "{text}");
        }
        for text in ["100.64.0.0", "100.127.255.255", "172.31.255.255"] {
            assert!(parse_public_ip(text).is_err(), "{text}");
        }
    }
}

mod ipv6_address {
    use super::*;

    #[test]
    fn is_rejected() {
        assert_eq!(
            error_text("2001:db8::5"),
            "'2001:db8::5' is an IPv6 address, jacktv needs an IPv4 address"
        );
    }
}

mod other_text {
    use super::*;

    #[test]
    fn is_rejected() {
        for text in ["example.com", "203.0.113", "203.0.113.256"] {
            assert_eq!(error_text(text), format!("'{text}' isn't an IPv4 address"));
        }
    }
}
