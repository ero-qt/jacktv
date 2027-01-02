use std::fs;

use axum::http::StatusCode;
use serde_json::Value;

use super::{Setup, file_with_address, report::read_report};
use crate::{
    Server, mode, start_app,
    vpn::{FILE, Tokens, fakes::Behavior},
};

const NAME: &str = "example-vpn.conf";

async fn upload(server: &Server, tokens: &Tokens, name: &str) {
    upload_file(server, tokens, name, FILE).await;
}

async fn upload_file(server: &Server, tokens: &Tokens, name: &str, file: &str) {
    let answer = server
        .save_named_vpn_file(&tokens.admin, name, file.to_owned())
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{name:?}");
}

async fn read_name(server: &Server, tokens: &Tokens) -> Value {
    let answer = server.show_vpn_status(&tokens.admin).await;
    assert_eq!(answer.status, StatusCode::OK);
    let status: Value = serde_json::from_str(&answer.body).unwrap();
    status["file_name"].clone()
}

mod reload {
    use super::*;

    #[tokio::test]
    async fn shows_uploaded_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        for name in [NAME, "Büro & Zuhause + 100 %.conf", "🎬.conf", "../wg.conf"] {
            upload(&server, &tokens, name).await;

            assert_eq!(read_name(&server, &tokens).await, name);
            assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
        }
    }
}

mod program_restart {
    use super::*;

    #[tokio::test]
    async fn keeps_name() {
        let (mut server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;

        server.app = start_app(server.data_dir.path());

        assert_eq!(read_name(&server, &tokens).await, NAME);
    }
}

mod file_replaced_by_hand {
    use super::*;

    #[tokio::test]
    async fn has_no_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;

        fs::write(server.vpn_file(), file_with_address()).unwrap();

        assert_eq!(read_name(&server, &tokens).await, Value::Null);
    }
}

mod upload_without_name {
    use super::*;

    #[tokio::test]
    async fn removes_old_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;

        let answer = server.save_vpn_file(&tokens.admin, FILE).await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
        assert_eq!(read_name(&server, &tokens).await, Value::Null);
    }
}

mod bad_name {
    use super::*;

    #[tokio::test]
    async fn saves_file_without_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;

        upload_file(&server, &tokens, "wg\n0.conf", &file_with_address()).await;

        assert_eq!(read_name(&server, &tokens).await, Value::Null);
        assert_eq!(
            fs::read_to_string(server.vpn_file()).unwrap(),
            file_with_address()
        );
    }
}

mod broken_query {
    use super::*;

    #[tokio::test]
    async fn saves_file_without_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        for query in [
            "",
            "name",
            "name=",
            "name=a.conf&name=b.conf",
            "Name=a.conf",
            "%",
        ] {
            upload(&server, &tokens, NAME).await;
            let address = format!("/api/vpn/file?{query}");
            let answer = server
                .put_vpn_file(&tokens.admin, &address, file_with_address())
                .await;

            assert_eq!(answer.status, StatusCode::NO_CONTENT, "{query}");
            assert_eq!(read_name(&server, &tokens).await, Value::Null, "{query}");
            assert_eq!(
                fs::read_to_string(server.vpn_file()).unwrap(),
                file_with_address()
            );
        }
    }
}

mod failed_upload {
    use super::*;

    #[tokio::test]
    async fn keeps_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;
        fs::create_dir(server.temporary_vpn_file()).unwrap();

        for (token, file, status) in [
            ("unknown", FILE, StatusCode::UNAUTHORIZED),
            (&tokens.friend, FILE, StatusCode::FORBIDDEN),
            (&tokens.admin, "", StatusCode::UNPROCESSABLE_ENTITY),
            (&tokens.admin, FILE, StatusCode::INTERNAL_SERVER_ERROR),
        ] {
            let answer = server.save_named_vpn_file(token, "new.conf", file).await;

            assert_eq!(answer.status, status);
            assert_eq!(read_name(&server, &tokens).await, NAME, "{status}");
        }
    }
}

mod uploads_at_once {
    use super::*;

    #[tokio::test]
    async fn name_belongs_to_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let other_file = file_with_address();

        for _ in 0..50 {
            tokio::join!(
                upload_file(&server, &tokens, "first.conf", FILE),
                upload_file(&server, &tokens, "second.conf", &other_file),
                upload_file(&server, &tokens, "first.conf", FILE),
                upload_file(&server, &tokens, "second.conf", &other_file),
            );

            let saved_file = fs::read_to_string(server.vpn_file()).unwrap();
            let name = if saved_file == FILE {
                "first.conf"
            } else {
                "second.conf"
            };
            assert_eq!(read_name(&server, &tokens).await, name);
        }
    }
}

mod broken_name_file {
    use super::*;

    #[tokio::test]
    async fn is_replaced_by_next_upload() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        for content in ["", "{\"name\": \"wg", "null", "{\"name\":\"wg.conf\"}"] {
            upload(&server, &tokens, NAME).await;
            fs::write(server.vpn_name_file(), content).unwrap();
            assert_eq!(read_name(&server, &tokens).await, Value::Null, "{content}");

            upload(&server, &tokens, NAME).await;
            assert_eq!(read_name(&server, &tokens).await, NAME, "{content}");
        }
    }
}

mod name_file {
    use super::*;

    #[tokio::test]
    async fn is_private() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        upload(&server, &tokens, NAME).await;

        assert_eq!(mode(&server.vpn_name_file()), 0o600);
        // Gluetun's container has this folder
        for entry in fs::read_dir(server.vpn_dir()).unwrap() {
            let path = entry.unwrap().path();
            assert!(!fs::read_to_string(&path).unwrap().contains(NAME));
        }
    }
}

mod failed_name_save {
    use super::*;

    #[tokio::test]
    async fn saves_file_without_name() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        upload(&server, &tokens, NAME).await;
        // makes the save fail for root too because `jacktv` only removes a leftover file
        fs::create_dir(server.temporary_vpn_name_file()).unwrap();

        upload_file(&server, &tokens, "new.conf", &file_with_address()).await;

        assert_eq!(read_name(&server, &tokens).await, Value::Null);
        assert_eq!(
            fs::read_to_string(server.vpn_file()).unwrap(),
            file_with_address()
        );
    }
}

mod failed_run {
    use super::*;

    #[tokio::test]
    async fn has_no_name_in_report() {
        let setup = Setup::new(Behavior {
            start: || Ok(false),
            log: |_| Some("end of VPN".to_owned()),
            ..Behavior::default()
        })
        .await;
        upload(&setup.server, &setup.tokens, NAME).await;
        setup.result().await;

        assert_eq!(read_name(&setup.server, &setup.tokens).await, NAME);
        assert!(!read_report(&setup).await.contains(NAME));
    }
}
