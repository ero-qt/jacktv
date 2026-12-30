use std::{fs, io};

use server::{GLUETUN_FILE, VPN_FILE};

use super::{FINISHED, SERVER_NOT_FOUND, STOP, Setup};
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

            assert_eq!(setup.result().await, FINISHED);
            assert_eq!(setup.system.calls()[..2], ["lookup vpn.example.com", STOP]);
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

mod odd_name {
    use super::*;

    #[tokio::test]
    async fn is_returned() {
        let mut setup = Setup::new(Behavior::default()).await;

        for name in ["", "vpn example", r#"vpn","status":"finished"#, "vpn\t\\"] {
            setup
                .reset(Behavior {
                    lookup: || Err(io::ErrorKind::NotFound.into()),
                    ..Behavior::default()
                })
                .await;

            setup.save(&FILE.replace("vpn.example.com", name)).await;

            assert_eq!(setup.result().await, SERVER_NOT_FOUND);
            assert_eq!(setup.status().await["server"], name);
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

            assert_eq!(setup.result().await, SERVER_NOT_FOUND);
            assert_eq!(setup.status().await["server"], "vpn.example.com");
            assert_eq!(*setup.system.calls(), ["lookup vpn.example.com", STOP]);
        }
    }
}

mod address {
    use super::*;

    #[tokio::test]
    async fn copies_file() {
        let setup = Setup::new(Behavior::default()).await;
        let file = FILE.replace("vpn.example.com", "[2001:db8::9]");

        setup.save(&file).await;

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(setup.system.calls()[0], STOP);
        assert_eq!(setup.status().await["server"], "2001:db8::9");
        assert_eq!(setup.gluetun_file(), file);
    }
}
