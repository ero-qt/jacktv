use crate::vpn::is_valid_name;

mod normal_name {
    use super::*;

    #[test]
    fn is_valid() {
        for name in [
            "wg0.conf",
            "Büro 2.conf",
            "👩‍💻.conf",
            "../wg0.conf",
            &"ä".repeat(127),
            &"a".repeat(255),
        ] {
            assert!(is_valid_name(name), "{name:?}");
        }
    }
}

mod bad_name {
    use super::*;

    #[test]
    fn is_not_valid() {
        for name in [
            "",
            " ",
            "wg\n0.conf",
            "wg\0.conf",
            "wg\u{85}.conf",
            "wg\u{202e}fnoc.exe",
            "wg\u{2066}.conf",
            &"ä".repeat(128),
            &"a".repeat(256),
        ] {
            assert!(!is_valid_name(name), "{name:?}");
        }
    }
}
