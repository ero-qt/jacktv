use std::net::Ipv4Addr;

use crate::domain::{DomainError, parse_domain};

fn parse(text: &str) -> Result<String, DomainError> {
    parse_domain(text).map(|domain| domain.to_string())
}

mod domain {
    use super::*;

    #[test]
    fn is_lowercase() {
        for (text, domain) in [
            ("example.com", "example.com"),
            (" Jacktv.Example.COM\n", "jacktv.example.com"),
            ("a-1.xn--p1ai", "a-1.xn--p1ai"),
            ("jacktv.example.com.", "jacktv.example.com"),
        ] {
            assert_eq!(parse(text).as_deref(), Ok(domain));
        }
    }
}

mod url {
    use super::*;

    #[test]
    fn gives_its_domain() {
        for url in [
            "https://jacktv.example.com",
            "HTTP://jacktv.example.com/",
            "https://jacktv.example.com/some/path",
            "https://jacktv.example.com?a=1",
            "https://jacktv.example.com#code",
            "https://jacktv.example.com:8443/some/path?a=https://example.com/#code",
            "https://jacktv.example.com.:443",
            "jacktv.example.com:443",
        ] {
            assert_eq!(parse(url).as_deref(), Ok("jacktv.example.com"), "{url}");
        }
    }
}

mod ip_address {
    use super::*;

    #[test]
    fn is_rejected() {
        assert_eq!(
            parse("203.0.113.5"),
            Err(DomainError::Address(Ipv4Addr::new(203, 0, 113, 5)))
        );
        for address in ["2001:db8::5", "203.0.113.5.6", "1.0x7f"] {
            assert!(parse(address).is_err(), "{address}");
        }
    }
}

mod non_ascii_name {
    use super::*;

    #[test]
    fn needs_xn_form() {
        assert_eq!(
            parse_domain("bücher.example").unwrap_err().to_string(),
            "'bücher.example' has non-ASCII characters, enter its 'xn--' form"
        );
    }
}

mod wrong_name {
    use super::*;

    #[test]
    fn is_rejected() {
        let long_label = format!("{}.com", "a".repeat(64));
        let long_name = format!("{}com", "a.".repeat(126));

        for name in [
            "",
            "localhost",
            ".example.com",
            "jacktv..example.com",
            "-jacktv.example.com",
            "jacktv-.example.com",
            "*.example.com",
            "my_jacktv.example.com",
            "jacktv.example.com:https",
            "user@jacktv.example.com",
            "jacktv example.com",
            "jacktv.example.com\nexample.com",
            &long_label,
            &long_name,
        ] {
            assert_eq!(
                parse(name),
                Err(DomainError::NotDomain(name.to_owned())),
                "{name}"
            );
        }
    }
}

mod longest_name {
    use super::*;

    #[test]
    fn is_accepted() {
        let label = "a".repeat(63);
        // has 253 characters, the most that DNS allows
        let name = format!("{label}.{label}.{label}.{}", "a".repeat(61));

        assert_eq!(parse(&name), Ok(name.clone()));
        let too_long = format!("{name}a");
        assert_eq!(parse(&too_long), Err(DomainError::NotDomain(too_long)));
        let domain = parse_domain(&name[64..]).unwrap();
        assert!(domain.with_subdomain(&label).is_ok());
        assert!(domain.with_subdomain(&format!("a.{label}")).is_err());
    }
}

mod subdomain {
    use super::*;

    #[test]
    fn goes_before_domain() {
        let domain = parse_domain("example.com").unwrap();

        for (subdomain, name) in [
            ("jacktv", "jacktv.example.com"),
            (" Jacktv.TV ", "jacktv.tv.example.com"),
            (" @ ", "example.com"),
        ] {
            let full_name = domain.with_subdomain(subdomain).unwrap();
            assert_eq!(full_name.as_str(), name);
        }
        for subdomain in ["", "jacktv.", "jacktv/", "https://jacktv"] {
            assert!(domain.with_subdomain(subdomain).is_err(), "{subdomain}");
        }
    }
}
