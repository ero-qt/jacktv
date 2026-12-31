use crate::vpn::{missing_keys, read_server};

const ALL_KEYS: [&str; 4] = ["PrivateKey", "Address", "PublicKey", "Endpoint"];

const FILE: &str = "\
[Interface]
PrivateKey = private+key/0=
Address = 10.0.0.2/32
DNS = 10.0.0.1

[Peer]
PublicKey = public+key/0=
AllowedIPs = 0.0.0.0/0
Endpoint = vpn.example.com:51820
";

fn assert_missing<T: AsRef<[u8]>>(files: impl IntoIterator<Item = T>, keys: &[&str]) {
    for file in files {
        let file = file.as_ref();

        assert_eq!(
            missing_keys(file),
            keys,
            "{}",
            String::from_utf8_lossy(file)
        );
    }
}

fn assert_server(file: &str, server: &str, port: &str) {
    assert_eq!(
        read_server(file.as_bytes()),
        Some((server.to_owned(), port.to_owned())),
        "{file}"
    );
}

mod complete_file {
    use super::*;

    #[test]
    fn has_all_keys() {
        assert_missing(
            [
                FILE.to_lowercase(),
                FILE.to_uppercase(),
                FILE.replace(" = ", "="),
                FILE.replace(" = ", "\t:  "),
                FILE.replace('\n', " # comment\n  "),
                FILE.replace('\n', "\n; comment\n#[Other]\n"),
                FILE.replace("[Peer]", "[Other]\nEndpoint =\n[Peer]"),
                FILE.replace("vpn.example.com", "[2001:db8::1]"),
                FILE.replace("10.0.0.2/32", "fd00::2/128, 10.0.0.2/32"),
                FILE.replace("[Peer]", "[Peer] # comment"),
                FILE.replace("private+key/0=", "\"private+key/0=\""),
            ],
            &[],
        );
    }
}

mod several_peers {
    use super::*;

    // Gluetun merges the sections and uses the last value of each key
    #[test]
    fn use_last_value() {
        assert_missing(
            [
                format!("{FILE}[Peer]\nPublicKey = other\n"),
                FILE.replace("[Peer]", "[Peer]\nEndpoint =\n[Peer]"),
            ],
            &[],
        );
        assert_missing([format!("{FILE}[Peer]\nEndpoint =\n")], &["Endpoint"]);
    }

    #[test]
    fn use_last_server() {
        assert_server(
            &format!("{FILE}[Peer]\nEndpoint = other.example.com:1\n"),
            "other.example.com",
            ":1",
        );
        assert_server(
            &FILE.replace("[Peer]", "[Peer]\nEndpoint = 203.0.113.9:1\n[Peer]"),
            "vpn.example.com",
            ":51820",
        );
    }
}

mod incomplete_file {
    use super::*;

    #[test]
    fn misses_key() {
        for name in ALL_KEYS {
            let key = format!("{name} = ");

            let files = [
                FILE.replace(&key, "Other = "),
                FILE.replace(&key, &format!("#{key}")),
                FILE.replace(&key, &format!("; {key}")),
                FILE.replace(&key, &format!("{key} \nOther = ")),
                FILE.replace(&key, &format!("{key}# ")),
                FILE.replace(&key, &format!("{key};")),
                FILE.replace(&key, &format!("{key}\"\" # ")),
                FILE.replace(&key, &format!("{key}'';")),
            ];
            assert_missing(files, &[name]);
        }
    }

    #[test]
    fn misses_all_keys() {
        let files = ["", "[Interface]\n[Peer]\n", "PrivateKey", "{}"];

        assert_missing(files, &ALL_KEYS);
    }
}

mod keys_in_wrong_section {
    use super::*;

    #[test]
    fn are_missing() {
        let swapped = FILE
            .replace("[Interface]", "[Other]")
            .replace("[Peer]", "[Interface]")
            .replace("[Other]", "[Peer]");

        let without_sections = FILE.replace("[Interface]", "").replace("[Peer]", "");

        assert_missing([swapped, without_sections], &ALL_KEYS);
    }
}

mod section_comment_with_bracket {
    use super::*;

    // Gluetun reads the name of a section up to the last `]` in the line
    #[test]
    fn hides_section() {
        let file = FILE.replace("[Peer]", "[Peer] # [comment]");

        assert_missing([file], &["PublicKey", "Endpoint"]);
    }
}

mod file_without_utf8 {
    use super::*;

    #[test]
    fn misses_all_keys() {
        let mut file = FILE.as_bytes().to_vec();
        file.push(0xff);

        assert_missing([file], &ALL_KEYS);
    }
}

mod server_name {
    use super::*;

    #[test]
    fn is_read() {
        let long_name = [&"a".repeat(63)[..]; 4].join(".")[..253].to_owned();

        for (file, name) in [
            (FILE.replace('\n', "\r\n"), "vpn.example.com"),
            (format!("\u{feff}{FILE}"), "vpn.example.com"),
            (FILE.trim_end().to_owned(), "vpn.example.com"),
            (FILE.to_uppercase(), "VPN.EXAMPLE.COM"),
            (
                FILE.replace("vpn.example.com:51820", "\"vpn.example.com:51820\" # name"),
                "vpn.example.com",
            ),
            (FILE.replace("vpn.example.com", &long_name), &long_name),
        ] {
            assert_server(&file, name, ":51820");
        }
    }
}

mod server_address {
    use super::*;

    #[test]
    fn is_read() {
        for (endpoint, address, port) in [
            ("203.0.113.9:51820", "203.0.113.9", ":51820"),
            ("203.0.113.9", "203.0.113.9", ""),
            ("[2001:db8::9]:51820", "2001:db8::9", ":51820"),
            ("2001:db8::9", "2001:db8::9", ""),
        ] {
            let file = FILE.replace("vpn.example.com:51820", endpoint);

            assert_server(&file, address, port);
        }
    }
}
