use axum::http::{HeaderMap, HeaderValue};

use crate::login_tries::caller_address;

fn read(headers: &[&[u8]]) -> String {
    let headers: HeaderMap = headers
        .iter()
        .map(|header| {
            let value = HeaderValue::from_bytes(header).unwrap();
            ("x-forwarded-for".parse().unwrap(), value)
        })
        .collect();

    caller_address(&headers).to_string()
}

mod several_addresses {
    use super::*;

    #[test]
    fn uses_last() {
        for headers in [
            &[b"192.0.2.1".as_slice()] as &[&[u8]],
            &[b"192.0.2.9, 192.0.2.1"],
            &[b"192.0.2.9,192.0.2.1 "],
            &[b"192.0.2.9", b"192.0.2.1"],
            &[b"192.0.2.9", b"192.0.2.8, 192.0.2.1"],
            &[b"unknown, 192.0.2.1"],
            &[b"\xff, 192.0.2.1"],
        ] {
            assert_eq!(read(headers), "192.0.2.1", "{headers:?}");
        }
    }
}

mod ipv6_address {
    use super::*;

    #[test]
    fn is_same_in_long_and_short_form() {
        for header in ["2001:db8::1", "2001:0DB8:0:0:0:0:0:1"] {
            assert_eq!(read(&[header.as_bytes()]), "2001:db8::1");
        }
    }
}

mod no_valid_address {
    use super::*;

    #[test]
    fn is_localhost() {
        for headers in [
            &[] as &[&[u8]],
            &[b""],
            &[b"unknown"],
            &[b"\xff"],
            &[b"192.0.2.1:80"],
            &[b"192.0.2.1,"],
            &[b"192.0.2.1", b"unknown"],
        ] {
            assert_eq!(read(headers), "127.0.0.1", "{headers:?}");
        }
    }
}
