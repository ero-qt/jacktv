use std::{fs, net::Ipv4Addr};

use tempfile::tempdir;

use crate::{
    ACCOUNTS_FILE, Settings, VPN_FILE, report::private_values::PrivateValues, vpn::VpnStatus,
};

const KEY: &str = "aB3+dE6/gH9jK2mN5pQ8sT1vW4yZ7bC0eF3hJ6kL9n0=";

fn with_env(env: &str) -> PrivateValues {
    let mut values = PrivateValues::default();
    values.add_env(env);
    values
}

fn with_wireguard_file(file: &str) -> PrivateValues {
    let mut values = PrivateValues::default();
    values.add_wireguard_file(file);
    values
}

fn assert_replaced(values: &PrivateValues, cases: &[(&str, &str)]) {
    for (log, expected) in cases {
        assert_eq!(values.replace_in(log), *expected, "{log}");
    }
}

mod accounts_file {
    use super::*;

    // a service test can't break this file because the request for the report reads it for the login
    #[test]
    fn is_required_to_be_readable() {
        let data_dir = tempdir().unwrap();
        fs::create_dir(data_dir.path().join("wireguard")).unwrap();
        for file in [
            "vpn.env",
            "postgres.env",
            "jackui.env",
            "jackett_api_key.txt",
            VPN_FILE,
        ] {
            fs::write(data_dir.path().join(file), "").unwrap();
        }
        let address = (Ipv4Addr::LOCALHOST, 0).into();
        let settings = Settings {
            data_dir: data_dir.path().to_path_buf(),
            log_dir: data_dir.path().to_path_buf(),
            public_ip: None,
            gluetun_control: address,
            gluetun_proxy: address,
            jackui: address,
        };
        let read_error = || PrivateValues::read(&settings, &VpnStatus::new()).err();

        assert_eq!(read_error(), None);
        fs::write(data_dir.path().join(ACCOUNTS_FILE), "[").unwrap();
        assert_eq!(read_error(), Some(ACCOUNTS_FILE));
    }
}

mod password {
    use super::*;

    #[test]
    fn is_replaced_in_each_form() {
        let values = with_env("PASSWORD=Tr\"ub&a/dor é9");

        assert_replaced(
            &values,
            &[
                (r#"is Tr"ub&a/dor é9!"#, "is <PASSWORD>!"),
                (r#"is TR"UB&A/DOR É9!"#, "is <PASSWORD>!"),
                (r#"{"p":"Tr\"ub&a/dor é9"}"#, r#"{"p":"<PASSWORD>"}"#),
                (r#"{"p":"Tr\"ub\u0026a/dor é9"}"#, r#"{"p":"<PASSWORD>"}"#),
                ("p=Tr%22ub%26a%2Fdor%20%C3%A99", "p=<PASSWORD>"),
                ("p=tr%22ub%26a%2fdor%20%c3%a99", "p=<PASSWORD>"),
            ],
        );
    }

    #[test]
    fn is_replaced_in_pieces() {
        let values = with_env("PASSWORD=correcthorsebattery");

        assert_replaced(
            &values,
            &[
                ("a=correctho b=rsebattery", "a=<PASSWORD> b=<PASSWORD>"),
                (r#"["correct","horsebattery"]"#, r#"["<PASSWORD>"]"#),
                ("correcthor...", "<PASSWORD>..."),
                (
                    "2026-12-30T10:00:00+00:00 app[7]: correctho\n\
                     2026-12-30T10:00:00+00:00 app[7]: rsebattery",
                    "2026-12-30T10:00:00+00:00 app[7]: <PASSWORD>",
                ),
            ],
        );
    }

    #[test]
    fn with_spaces_is_replaced_in_2_fields() {
        let values = with_env("PASSWORD=apple banana");

        assert_replaced(
            &values,
            &[(
                r#"first="apple" second="banana""#,
                r#"first="<PASSWORD>" second="<PASSWORD>""#,
            )],
        );
    }

    #[test]
    fn with_repeated_letter_is_replaced() {
        let values = with_env("PASSWORD=aaaaaaaaaaaaa");

        assert_replaced(&values, &[("is aaaaaaaaaaaaa.", "is <PASSWORD>.")]);
    }

    #[test]
    fn with_10_letters_is_replaced_in_2_fields() {
        let values = with_env("PASSWORD=Kiwi7Mango");

        assert_replaced(
            &values,
            &[
                (r#"a="Kiwi7" b="Mango""#, r#"a="<PASSWORD>" b="<PASSWORD>""#),
                ("kiwi7ma...", "<PASSWORD>..."),
                ("mangos and kiwi", "mangos and <PASSWORD>"),
            ],
        );
    }

    #[test]
    fn before_bracket_is_replaced() {
        let values = with_env("PASSWORD=correcthorse");

        assert_replaced(
            &values,
            &[
                ("1 is correcthorse [x]: end", "1 is <PASSWORD> [x]: end"),
                ("2 correcthorse[x]: end", "2 <PASSWORD>[x]: end"),
            ],
        );
    }

    #[test]
    fn with_few_letters_is_replaced() {
        let values = with_env("SHORT=x1\nSYMBOLS=\"!?!?$$!?\"");

        assert_replaced(
            &values,
            &[
                ("x1 X1 ax1 x12", "<SHORT> <SHORT> ax1 x12"),
                ("is !?!?$$!?", "is <SYMBOLS>"),
            ],
        );
    }

    #[test]
    fn in_color_is_replaced() {
        let values = with_env("NAME=bob");

        assert_replaced(&values, &[("\u{1b}[32mbob\u{1b}[0m", "<NAME>")]);
    }
}

mod env {
    use super::*;

    #[test]
    fn values_in_json_are_replaced() {
        let values =
            with_env(r#"ROLE={"auth":"apikey","apikey":"control\u002dkey","n":["inner1"]}"#);

        assert_replaced(
            &values,
            &[
                ("is control-key", "is <ROLE>"),
                (r"is control\u002dkey", "is <ROLE>"),
                ("inner1", "<ROLE>"),
            ],
        );
    }

    #[test]
    fn comments_are_replaced() {
        assert_replaced(
            &with_env("# PASSWORD=old-password\r\n"),
            &[("old-password", "<PASSWORD>")],
        );
    }

    #[test]
    fn cache_limit_changes_nothing() {
        let log = "12:10:50 JackUI read 50 files";

        for env in [
            "JACKUI_STREAM_MAX_GB=50\n",
            "# JACKUI_STREAM_MAX_GB=50\r\n",
            "\tJACKUI_STREAM_MAX_GB=50\n",
        ] {
            assert_replaced(&with_env(env), &[(log, log)]);
        }
    }

    #[test]
    fn empty_values_change_nothing() {
        assert_replaced(&with_env("PASSWORD=\n\nOTHER=\"\""), &[("a b", "a b")]);
    }
}

mod wireguard_file {
    use super::*;

    #[test]
    fn keys_of_all_sections_are_replaced() {
        for (key, name) in [
            ("PrivateKey", "PrivateKey"),
            ("PRESHAREDKEY", "PresharedKey"),
            ("publickey", "PublicKey"),
            ("#PublicKey", "PublicKey"),
        ] {
            let file =
                format!("[Peer]\r\n{key} : \"{KEY}\" # comment\r\n[Peer]\n{key}=other+key/0=\n");

            // the last `=` stays because it only fills up the length of a key
            assert_replaced(
                &with_wireguard_file(&file),
                &[
                    (&format!("key {KEY}"), &format!("key <{name}>=")),
                    ("other+key/0", &format!("<{name}>")),
                ],
            );
        }
    }

    #[test]
    fn server_is_replaced() {
        for (endpoint, log) in [
            (
                "nl1.example.com:51820",
                "lookup NL1.example.com: no such host",
            ),
            ("a.example:51820", "lookup a.example: no such host"),
            ("203.0.113.9:51820", "lookup 203.0.113.9: no such host"),
            ("[2001:db8::9]:51820", "lookup 2001:DB8:0::9: no such host"),
            ("2001:db8::9", "lookup 2001:db8::9: no such host"),
            (
                "198-51-100-7.vpn.example.com:51820",
                "lookup 198-51-100-7.vpn.example.com: no such host",
            ),
        ] {
            assert_replaced(
                &with_wireguard_file(&format!("Endpoint = {endpoint}")),
                &[(log, "lookup <VPN server>: no such host")],
            );
        }
    }

    #[test]
    fn address_is_replaced() {
        assert_replaced(
            &with_wireguard_file("Address = 10.0.0.2/32, fd00::2/128"),
            &[("10.0.0.2/32 fd00::2", "<VPN address>/32 <VPN address>")],
        );
    }
}

mod ip_address {
    use super::*;

    #[test]
    fn outside_of_loopback_is_replaced() {
        assert_replaced(
            &PrivateValues::default(),
            &[
                ("to 192.0.2.1:80.", "to <address>:80."),
                ("ip=192.0.2.1,10.0.0.1", "ip=<address>,<address>"),
                ("host-192-0-2-1.example", "host-<address>.example"),
                ("[2001:db8::1]:80", "[<address>]:80"),
                ("::ffff:192.0.2.1", "<address>"),
                ("fe80::1%eth0", "<address>%eth0"),
                ("2001:0DB8:1:2:3:4:5:6", "<address>"),
            ],
        );
    }

    #[test]
    fn of_loopback_stays() {
        for log in [
            "127.0.0.1:8989",
            "[::1]:80",
            "10:00:00",
            "std::io",
            "v0.137.0",
            "5.4.2",
        ] {
            assert_eq!(PrivateValues::default().replace_in(log), log);
        }
    }
}

mod link {
    use super::*;

    #[test]
    fn with_token_is_replaced() {
        assert_replaced(
            &PrivateValues::default(),
            &[
                (
                    "see https://tv.example.com/reset?token=ab1 now",
                    "see <link> now",
                ),
                (r#"{"url":"/invite/ab1"}"#, r#"{"url":"<link>"}"#),
                (r#"path="/reset/ab1""#, r#"path="<link>""#),
                ("GET /results?apikey=ab1", "GET <link>"),
                ("GET http://localhost:9117/api?key=ab1", "GET <link>"),
                (
                    r#"{"url":"/invite?name=a\u0026code=ab1"}"#,
                    r#"{"url":"<link>"}"#,
                ),
                ("postgres://jackui:pass@localhost/db", "<account>"),
                ("mail to ada@example.com", "mail to <account>"),
            ],
        );
    }

    #[test]
    fn to_loopback_stays() {
        let log = "GET http://127.0.0.1:8989/healthz";

        assert_eq!(PrivateValues::default().replace_in(log), log);
    }
}

mod unknown_token {
    use super::*;

    #[test]
    fn is_replaced() {
        assert_replaced(
            &PrivateValues::default(),
            &[
                ("id 4f1c8a52-7be0-4d8f-9a63-0c5e2b7d1f90", "id <token>"),
                ("jwt eyJhbGciOiJIUzI1NiJ9abc.x", "jwt <token>.x"),
                ("a long_word_without_digits", "a long_word_without_digits"),
            ],
        );
    }
}

mod large_log {
    use super::*;

    #[test]
    fn is_replaced() {
        let log = "10.0.0.1 correcthorse 12:ab:cd-1.2.3 ".repeat(5000);

        assert_eq!(
            with_env("PASSWORD=correcthorse").replace_in(&log),
            "<address> <PASSWORD> 12:ab:cd-1.2.3 ".repeat(5000)
        );
    }
}

mod overlapping_values {
    use super::*;

    #[test]
    fn leave_nothing() {
        let mut values = with_env("FIRST=password-one\nSECOND=one-password-two");
        values.add("two-names", "account name");

        assert_replaced(
            &values,
            &[("a password-one-password-two-names b", "a <FIRST> b")],
        );
    }
}
