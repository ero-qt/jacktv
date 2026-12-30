use std::net::Ipv4Addr;

use crate::vpn::{vpn_status::Failure, vpn_test::check_address};

mod private_address {
    use super::*;

    #[test]
    fn is_not_hidden() {
        for address in [
            "10.0.0.2",
            "127.0.0.1",
            "169.254.1.1",
            "172.31.255.255",
            "192.168.1.5",
            "100.64.0.0",
            "100.127.255.255",
            "0.0.0.0",
            "255.255.255.255",
        ] {
            let result = check_address(address.parse().unwrap(), Ipv4Addr::new(192, 0, 2, 1));

            assert!(
                matches!(result, Err(Failure::AddressNotHidden)),
                "{address}"
            );
        }
    }
}
