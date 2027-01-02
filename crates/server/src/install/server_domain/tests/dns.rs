use std::{
    cell::Cell,
    io,
    net::{IpAddr, Ipv4Addr},
};

use crate::{
    domain::parse_domain,
    install::server_domain::{DnsRecord, create_record, find_problem, wait_for_dns},
};

const PUBLIC_IP: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 5);
const RECORD: &str = "Add this DNS record:

  Type   Name     Value
  A      jacktv   203.0.113.5";

fn record() -> DnsRecord {
    create_record(&parse_domain("example.com").unwrap(), "jacktv").unwrap()
}

fn addresses(addresses: &[&str]) -> io::Result<Vec<IpAddr>> {
    Ok(addresses
        .iter()
        .map(|address| address.parse().unwrap())
        .collect())
}

fn missing_name() -> io::Result<Vec<IpAddr>> {
    Err(io::Error::other(
        "failed to lookup address information: Name or service not known",
    ))
}

mod correct_record {
    use super::*;

    #[test]
    fn is_accepted() {
        // `getaddrinfo` can return an address more than once
        for result in [&["203.0.113.5"][..], &["203.0.113.5", "203.0.113.5"]] {
            assert_eq!(find_problem(&record(), PUBLIC_IP, addresses(result)), None);
        }
    }
}

mod missing_record {
    use super::*;

    #[test]
    fn is_shown() {
        for result in [missing_name(), addresses(&[])] {
            assert_eq!(
                find_problem(&record(), PUBLIC_IP, result).as_deref(),
                Some(RECORD)
            );
        }
    }
}

mod failed_lookup {
    use super::*;

    #[test]
    fn shows_cause() {
        let error = io::Error::other("Temporary failure in name resolution");

        let problem = find_problem(&record(), PUBLIC_IP, Err(error)).unwrap();

        assert_eq!(
            problem,
            format!(
                "{RECORD}\n\nCan't look up jacktv.example.com: Temporary failure in name resolution"
            )
        );
    }
}

mod other_address {
    use super::*;

    #[test]
    fn is_shown() {
        // providers' proxies have several addresses of both types
        let result = addresses(&["2001:db8::8", "198.51.100.8", "2001:db8::7", "198.51.100.7"]);

        let problem = find_problem(&record(), PUBLIC_IP, result).unwrap();

        assert_eq!(
            problem,
            format!(
                "{RECORD}

jacktv.example.com resolves to:

  198.51.100.7
  198.51.100.8
  2001:db8::7
  2001:db8::8

Turn off your DNS provider's proxy if it's on."
            )
        );
    }

    #[test]
    fn has_to_be_removed() {
        for (address, record_type) in [("198.51.100.7", "A"), ("2001:db8::5", "AAAA")] {
            let result = addresses(&[address, "203.0.113.5"]);

            let problem = find_problem(&record(), PUBLIC_IP, result).unwrap();

            let start = format!("Remove the {record_type} record with the value {address} ");
            assert!(problem.starts_with(&start), "{problem}");
        }
    }
}

mod hosts_file {
    use super::*;

    #[test]
    fn is_named() {
        // Debian adds the server's own name to `/etc/hosts` with 127.0.1.1
        for address in ["127.0.1.1", "::1"] {
            let problem = find_problem(&record(), PUBLIC_IP, addresses(&[address])).unwrap();

            assert_eq!(
                problem,
                format!(
                    "{RECORD}\n\nRemove jacktv.example.com from '/etc/hosts' because it resolves \
                     to {address} on this server."
                )
            );
        }
    }
}

mod domain_itself {
    use super::*;

    #[test]
    fn is_at_sign_in_record() {
        let record = create_record(&parse_domain("example.com").unwrap(), "@").unwrap();

        assert_eq!(
            find_problem(&record, PUBLIC_IP, missing_name()).as_deref(),
            Some(
                "Add this DNS record:

  Type   Name   Value
  A      @      203.0.113.5"
            )
        );
    }
}

mod new_record {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn ends_wait() {
        let lookups = Cell::new(0);
        let look_up = async || {
            lookups.set(lookups.get() + 1);
            match lookups.get() {
                1 | 2 => missing_name(),
                3 => addresses(&["198.51.100.7", "198.51.100.8"]),
                4 => addresses(&["198.51.100.8", "198.51.100.7"]),
                _ => addresses(&["203.0.113.5"]),
            }
        };
        let mut output = Vec::new();

        wait_for_dns(&record(), PUBLIC_IP, look_up, &mut |text| {
            output.push(text.to_owned());
        })
        .await;

        assert_eq!(lookups.get(), 5);
        // only prints the text again when the addresses change
        assert_eq!(output.len(), 2, "{output:?}");
        assert_eq!(
            output[0],
            format!("\n{RECORD}\n\nWaiting for jacktv.example.com to resolve to 203.0.113.5")
        );
    }
}
