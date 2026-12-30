use std::{fs, io};

use serde_json::{Value, json};
use server::{GLUETUN_FILE, VPN_FILE};

use super::{CONNECTED, STOP, Setup};
use crate::{
    mode,
    vpn::{FILE, fakes::Behavior},
};

mod known_name {
    use super::*;

    #[tokio::test]
    async fn is_looked_up() {
        let mut setup = Setup::new(Behavior::default()).await;

        for (endpoint, new_endpoint) in [
            ("vpn.example.com:51820", "203.0.113.7:51820"),
            ("vpn.example.com", "203.0.113.7"),
        ] {
            setup.reset(Behavior::default()).await;
            let file = FILE.replace("vpn.example.com:51820", endpoint);

            setup.save(&file).await;

            assert_eq!(setup.result().await, CONNECTED);
            assert_eq!(setup.vpn.calls()[..2], ["lookup vpn.example.com", STOP]);
            assert_eq!(
                setup.gluetun_file(),
                format!("{file}\n[Peer]\nEndpoint = {new_endpoint}\n")
            );
            let data_dir = setup.server.data_dir.path();
            assert_eq!(mode(&data_dir.join(GLUETUN_FILE)), 0o600);
            assert_eq!(fs::read_to_string(data_dir.join(VPN_FILE)).unwrap(), file);
        }
    }
}

mod file_format {
    use super::*;

    #[tokio::test]
    async fn is_read() {
        let long_name = [&"a".repeat(63)[..]; 4].join(".")[..253].to_owned();
        let mut setup = Setup::new(Behavior::default()).await;

        for (file, name) in [
            (FILE.replace('\n', "\r\n"), "vpn.example.com"),
            (format!("\u{feff}{FILE}"), "vpn.example.com"),
            (FILE.trim_end().to_owned(), "vpn.example.com"),
            (FILE.to_uppercase(), "VPN.EXAMPLE.COM"),
            (
                FILE.replace("vpn.example.com:51820", "\"vpn.example.com:51820\" # name"),
                "vpn.example.com",
            ),
            (
                format!("{FILE}[Peer]\nEndpoint = other.example.com:1\n"),
                "other.example.com",
            ),
            (
                FILE.replace("[Peer]", "[Peer]\nEndpoint = 203.0.113.9:1\n[Peer]"),
                "vpn.example.com",
            ),
            (FILE.replace("vpn.example.com", &long_name), &long_name),
        ] {
            setup.reset(Behavior::default()).await;

            setup.save(&file).await;

            assert_eq!(setup.result().await, CONNECTED, "{file}");
            assert_eq!(setup.vpn.calls()[0], format!("lookup {name}"));
            assert!(setup.gluetun_file().starts_with(&file));
        }
    }
}

mod odd_name {
    use super::*;

    #[tokio::test]
    async fn is_returned() {
        let mut setup = Setup::new(Behavior::default()).await;

        for name in ["", "vpn example", r#"vpn","status":"connected"#, "vpn\t\\"] {
            setup
                .reset(Behavior {
                    lookup: || Err(io::ErrorKind::NotFound.into()),
                    ..Behavior::default()
                })
                .await;

            setup.save(&FILE.replace("vpn.example.com", name)).await;

            assert_eq!(
                serde_json::from_str::<Value>(&setup.result().await).unwrap(),
                json!({ "status": "failed", "reason": "server_not_found", "server": name })
            );
        }
    }
}

mod unknown_name {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;

        for lookup in [
            (|| Err(io::ErrorKind::NotFound.into())) as fn() -> io::Result<_>,
            || Ok(vec!["2001:db8::7".parse().unwrap()]),
        ] {
            setup
                .reset(Behavior {
                    lookup,
                    ..Behavior::default()
                })
                .await;

            setup.save(FILE).await;

            assert_eq!(
                setup.result().await,
                r#"{"status":"failed","reason":"server_not_found","server":"vpn.example.com"}"#
            );
            assert_eq!(*setup.vpn.calls(), ["lookup vpn.example.com", STOP]);
        }
    }
}

mod address {
    use super::*;

    #[tokio::test]
    async fn copies_file() {
        let mut setup = Setup::new(Behavior::default()).await;

        for endpoint in [
            "203.0.113.9:51820",
            "203.0.113.9",
            "[2001:db8::9]:51820",
            "2001:db8::9",
        ] {
            setup.reset(Behavior::default()).await;
            let file = FILE.replace("vpn.example.com:51820", endpoint);

            setup.save(&file).await;

            assert_eq!(setup.result().await, CONNECTED);
            assert_eq!(setup.vpn.calls()[0], STOP);
            assert_eq!(setup.gluetun_file(), file);
        }
    }
}
