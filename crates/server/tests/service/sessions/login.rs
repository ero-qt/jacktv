use std::{
    fs,
    future::ready,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};

use super::WRONG_PASSWORD;
use crate::{PASSWORD, Server, add_link, mode, post, send, sha256_hex};

mod right_password {
    use super::*;

    #[tokio::test]
    async fn starts_session() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(login.status, StatusCode::NO_CONTENT);
        assert_eq!(login.body, "");
        let account = server.show_account(login.token()).await;
        assert_eq!(account.status, StatusCode::OK);
        assert_eq!(account.body, r#"{"name":"ada","admin":true}"#);
    }

    #[tokio::test]
    async fn sets_cookie() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", PASSWORD).await;

        let token = login.token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let cookies: Vec<_> = login.headers.get_all(header::SET_COOKIE).iter().collect();
        assert_eq!(
            cookies,
            [&format!(
                "__Host-jacktv={token}; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age=2592000"
            )]
        );
    }

    #[tokio::test]
    async fn stores_only_hash() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", PASSWORD).await;

        let token = login.token();
        assert_eq!(server.sessions()[0]["token_hash"], sha256_hex(token));
        assert!(
            !fs::read_to_string(server.sessions_file())
                .unwrap()
                .contains(token)
        );
        assert_eq!(mode(&server.sessions_file()), 0o600);
        assert!(!server.temporary_sessions_file().exists());
    }

    #[tokio::test]
    async fn forbids_caching() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", PASSWORD).await;
        let account = server.show_account(login.token()).await;
        let logout = server.log_out(login.token()).await;

        assert_eq!(logout.status, StatusCode::NO_CONTENT);
        for answer in [&login, &account, &logout] {
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_wait() {
        let server = Server::with_account().await;
        let start = tokio::time::Instant::now();

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(login.status, StatusCode::NO_CONTENT);
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
}

mod wrong_password {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn returns_401() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", WRONG_PASSWORD).await;

        assert_eq!(login.status, StatusCode::UNAUTHORIZED);
        assert_eq!(login.body, "");
        assert!(!login.headers.contains_key(header::SET_COOKIE));
        assert!(server.sessions().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_1_second() {
        let server = Server::with_account().await;
        let start = tokio::time::Instant::now();

        server.log_in("ada", WRONG_PASSWORD).await;

        assert_eq!(start.elapsed().as_secs(), 1);
    }
}

mod unknown_name {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn answers_like_wrong_password() {
        let server = Server::with_account().await;

        let unknown = server.log_in("grace", PASSWORD).await;
        let wrong = server.log_in("ada", WRONG_PASSWORD).await;

        assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
        assert_eq!(unknown.status, wrong.status);
        assert_eq!(unknown.body, wrong.body);
        assert_eq!(unknown.headers, wrong.headers);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_1_second() {
        let server = Server::with_account().await;
        let start = tokio::time::Instant::now();

        server.log_in("grace", PASSWORD).await;

        assert_eq!(start.elapsed().as_secs(), 1);
    }

    // measures real time because hashing doesn't move Tokio's paused clock
    #[tokio::test(start_paused = true)]
    async fn hashes_too() {
        let server = Server::with_account().await;
        let start = Instant::now();

        server.log_in("grace", WRONG_PASSWORD).await;

        // a hash takes more than 100 ms and a login without a hash less than 1 ms
        assert!(start.elapsed() > Duration::from_millis(20));
    }
}

mod other_case {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn returns_401() {
        let server = Server::with_links(&["code"]);
        let created = server.create("code", "Ada", PASSWORD).await;
        assert_eq!(created.status, StatusCode::CREATED);

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(login.status, StatusCode::UNAUTHORIZED);
    }
}

mod names_differing_in_case {
    use super::*;

    #[tokio::test]
    async fn are_2_accounts() {
        let server = Server::with_links(&["first", "second"]);
        let accounts = [("first", "Ada"), ("second", "ada")];
        for (code, name) in accounts {
            let created = server
                .create(code, name, &format!("{PASSWORD} {name}"))
                .await;
            assert_eq!(created.status, StatusCode::CREATED);
        }

        for (_, name) in accounts {
            let login = server.log_in(name, &format!("{PASSWORD} {name}")).await;
            let account = server.show_account(login.token()).await;

            let account: Value = serde_json::from_str(&account.body).unwrap();
            assert_eq!(account["name"], name);
        }
    }
}

mod name_with_spaces {
    use super::*;

    #[tokio::test]
    async fn logs_in() {
        let server = Server::with_account().await;

        let login = server.log_in(" ada\n", PASSWORD).await;

        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }
}

mod password_with_spaces {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn returns_401() {
        let server = Server::with_account().await;

        let login = server.log_in("ada", &format!(" {PASSWORD} ")).await;

        assert_eq!(login.status, StatusCode::UNAUTHORIZED);
    }
}

mod blank_login {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn returns_401() {
        let server = Server::with_account().await;
        let start = tokio::time::Instant::now();

        for (name, password) in [("", ""), ("  ", PASSWORD), ("ada", ""), ("ada\0", PASSWORD)] {
            let login = server.log_in(name, password).await;

            assert_eq!(login.status, StatusCode::UNAUTHORIZED, "{name:?}");
        }
        assert_eq!(start.elapsed().as_secs(), 4);
    }
}

mod form_content_type {
    use super::*;

    #[tokio::test]
    async fn returns_415() {
        let server = Server::with_account().await;
        let login = json!({ "name": "ada", "password": PASSWORD }).to_string();

        // other websites can send these types without asking the server first
        for content_type in [
            "application/x-www-form-urlencoded",
            "multipart/form-data",
            "text/plain",
        ] {
            let request = Request::post("/api/login")
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(login.clone()))
                .unwrap();
            let answer = send(server.app.clone(), request).await;

            assert_eq!(answer.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        assert!(server.sessions().is_empty());
    }
}

mod malformed_login {
    use super::*;

    #[tokio::test]
    async fn returns_empty_body() {
        let server = Server::with_account().await;

        for (body, status) in [
            (r#"{"name":"ada","password":1234567}"#, 422),
            (r#"{"name":"ada"}"#, 422),
            (r#"{"name":"ada","password":"1234567"#, 400),
        ] {
            let answer = post(&server.app, "/api/login", body).await;

            assert_eq!(answer.status, status, "{body}");
            assert_eq!(answer.body, "");
        }
    }
}

mod broken_password_hash {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_account().await;
        let mut accounts = server.accounts();
        accounts[0]["password_hash"] = json!("broken");
        fs::write(server.accounts_file(), json!(accounts).to_string()).unwrap();

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(login.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(login.body, "");
        assert!(server.sessions().is_empty());
    }
}

mod login_with_old_cookie {
    use super::*;

    #[tokio::test]
    async fn ends_old_session() {
        let server = Server::with_account().await;
        let old = server.log_in("ada", PASSWORD).await;

        let new = server.log_in_again(old.token(), PASSWORD).await;

        assert_eq!(new.status, StatusCode::NO_CONTENT);
        assert_ne!(new.token(), old.token());
        assert_eq!(server.sessions().len(), 1);
        assert!(server.has_session(new.token()));
    }
}

mod wrong_login_with_cookie {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_session() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        let wrong = server.log_in_again(login.token(), WRONG_PASSWORD).await;

        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
        let account = server.show_account(login.token()).await;
        assert_eq!(account.status, StatusCode::OK);
    }
}

mod new_account_with_old_cookie {
    use super::*;

    #[tokio::test]
    async fn ends_old_session() {
        let server = Server::with_account().await;
        let old = server.log_in("ada", PASSWORD).await;
        add_link(server.data_dir.path(), "second");
        let account = json!({ "code": "second", "name": "grace", "password": PASSWORD });

        let created = server
            .post_with_cookie("/api/accounts", old.token(), account)
            .await;

        assert_eq!(created.status, StatusCode::CREATED);
        assert!(!server.has_session(old.token()));
        let account = server.show_account(created.token()).await;
        assert_eq!(account.body, r#"{"name":"grace","admin":false}"#);
    }
}

mod wrong_and_right_at_once {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn right_one_does_not_wait() {
        let server = Server::with_account().await;
        let start = tokio::time::Instant::now();
        let log_in = async |password| {
            let login = server.log_in("ada", password).await;
            (login.status, start.elapsed().as_secs())
        };

        let (wrong, right) = tokio::join!(log_in(WRONG_PASSWORD), log_in(PASSWORD));

        assert_eq!(wrong, (StatusCode::UNAUTHORIZED, 1));
        assert_eq!(right, (StatusCode::NO_CONTENT, 0));
    }
}

mod dropped_login {
    use super::*;

    #[tokio::test]
    async fn leaves_lock_free() {
        let server = Server::with_account().await;

        // polls the login once and drops it while the password is hashed
        tokio::select! {
            biased;
            _ = server.log_in("ada", WRONG_PASSWORD) => panic!("finished in 1 poll"),
            () = ready(()) => {}
        }

        let login = server.log_in("ada", PASSWORD).await;
        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }
}
