use crate::{
    domain::{Domain, parse_domain},
    install::server_domain::{Choice, choose, create_record},
};

fn domain(name: &str) -> Domain {
    parse_domain(name).unwrap()
}

mod option {
    use super::*;

    #[test]
    fn is_used_first() {
        for saved in [None, Some("old.example.com"), Some("*")] {
            let choice = choose(Some(domain("jacktv.example.com")), saved, true);

            assert_eq!(choice, Ok(Choice::Use(domain("jacktv.example.com"))));
        }
    }
}

mod saved_domain {
    use super::*;

    #[test]
    fn is_kept() {
        for saved in [
            "jacktv.example.com",
            "\"jacktv.example.com\"",
            "jacktv.example.com\r",
            "' Jacktv.Example.com '",
            "https://jacktv.example.com/",
        ] {
            assert_eq!(
                choose(None, Some(saved), true),
                Ok(Choice::Use(domain("jacktv.example.com"))),
                "{saved:?}"
            );
        }
    }

    #[test]
    fn has_to_be_correct() {
        assert!(choose(None, Some("*.example.com"), true).is_err());
    }
}

mod without_domain {
    use super::*;

    #[test]
    fn only_asks_if_possible() {
        for saved in [None, Some("\"\"")] {
            assert_eq!(choose(None, saved, true), Ok(Choice::Ask));
            assert_eq!(choose(None, saved, false), Ok(Choice::UseAddress));
        }
    }
}

mod subdomain {
    use super::*;

    #[test]
    fn is_name_of_record() {
        for (subdomain, name, full_name) in [
            ("Jacktv", "jacktv", "jacktv.example.com"),
            ("@", "@", "example.com"),
        ] {
            let record = create_record(&domain("example.com"), subdomain).unwrap();

            assert_eq!(record.name, name);
            assert_eq!(record.domain, domain(full_name));
        }
    }
}
