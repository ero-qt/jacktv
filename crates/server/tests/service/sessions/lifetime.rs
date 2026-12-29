use std::fs;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::json;

use super::{DAY, now};
use crate::{PASSWORD, SESSION_COOKIE, Server, add_link, send, sha256_hex, vpn};

mod no_cookie {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let server = Server::with_account().await;
        let request = Request::get("/api/me").body(Body::empty()).unwrap();

        let answer = send(server.app.clone(), request).await;

        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.body, "");
    }
}

mod unknown_token {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        for token in [&"0".repeat(64), &sha256_hex(login.token()), ""] {
            let answer = server.show_account(token).await;

            assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{token}");
        }
    }
}

mod several_cookies {
    use super::*;

    #[tokio::test]
    async fn uses_session_cookie() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        let token = login.token();

        for (cookies, status) in [
            (format!("a=1; {SESSION_COOKIE}={token}; b=2"), 200),
            (format!("jacktv={token}"), 401),
            (format!("__host-jacktv={token}"), 401),
            (format!("{SESSION_COOKIE}={}", token.to_uppercase()), 401),
            (format!("{SESSION_COOKIE}={}", "0".repeat(100_000)), 401),
            (format!("{SESSION_COOKIE}=%00%ff\"; ;="), 401),
        ] {
            let account = server.show_account_with_cookies(&cookies).await;

            assert_eq!(account.status, status, "{cookies}");
        }
    }
}

mod logged_out {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        let logout = server.log_out(login.token()).await;

        assert_eq!(logout.status, StatusCode::NO_CONTENT);
        assert!(server.sessions().is_empty());
        let account = server.show_account(login.token()).await;
        assert_eq!(account.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn removes_cookie() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        let logout = server.log_out(login.token()).await;

        assert_eq!(logout.token(), "");
        let cookie = logout.headers[header::SET_COOKIE].to_str().unwrap();
        // browsers ignore a `__Host-` cookie without `Secure` and `Path=/`
        for attribute in ["Secure", "Path=/", "Max-Age=0"] {
            assert!(cookie.split("; ").any(|part| part == attribute), "{cookie}");
        }
    }
}

mod logout_without_cookie {
    use super::*;

    // sends no cookie like a request from another website because of `SameSite=Strict`
    #[tokio::test]
    async fn leaves_browser_logged_in() {
        let server = Server::with_account().await;
        let request = Request::post("/api/logout").body(Body::empty()).unwrap();

        let logout = send(server.app.clone(), request).await;

        assert_eq!(logout.status, StatusCode::NO_CONTENT);
        assert!(!logout.headers.contains_key(header::SET_COOKIE));
    }
}

mod no_session {
    use super::*;

    #[tokio::test]
    async fn logout_returns_204() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        let without_cookie = Request::post("/api/logout").body(Body::empty()).unwrap();

        for logout in [
            send(server.app.clone(), without_cookie).await,
            server.log_out(&"0".repeat(64)).await,
        ] {
            assert_eq!(logout.status, StatusCode::NO_CONTENT);
        }
        assert!(server.has_session(login.token()));
    }
}

mod two_sessions {
    use super::*;

    #[tokio::test]
    async fn are_independent() {
        let server = Server::with_account().await;
        let first = server.log_in("ada", PASSWORD).await;
        let second = server.log_in("ada", PASSWORD).await;
        assert_ne!(first.token(), second.token());

        server.log_out(first.token()).await;

        let first = server.show_account(first.token()).await;
        let second = server.show_account(second.token()).await;
        assert_eq!(first.status, StatusCode::UNAUTHORIZED);
        assert_eq!(second.status, StatusCode::OK);
    }
}

mod restart {
    use super::*;

    #[tokio::test]
    async fn keeps_session() {
        let mut server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        server.app = server::app(server.data_dir.path().to_path_buf());

        let account = server.show_account(login.token()).await;
        assert_eq!(account.status, StatusCode::OK);
    }
}

mod visit_within_1_day {
    use super::*;

    #[tokio::test]
    async fn writes_nothing() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.age_sessions(DAY - 60);
        let before = fs::read(server.sessions_file()).unwrap();

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::OK);
        assert!(!account.headers.contains_key(header::SET_COOKIE));
        assert_eq!(fs::read(server.sessions_file()).unwrap(), before);
    }
}

mod idle_1_day {
    use super::*;

    #[tokio::test]
    async fn moves_end() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.age_sessions(DAY);
        let start = now();

        let account = server.show_account(login.token()).await;

        assert_eq!(account.token(), login.token());
        assert!(server.sessions()[0]["last_visit"].as_u64().unwrap() >= start);
    }

    #[tokio::test]
    async fn vpn_file_moves_end() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        let token = login.token();

        server.age_sessions(DAY);
        let answer = server.find_vpn_file(token).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert_eq!(answer.token(), token);

        for (file, status) in [
            (String::new(), 422),
            ("#".repeat(3 * 1024 * 1024), 413),
            (vpn::FILE.to_owned(), 204),
        ] {
            server.age_sessions(DAY);
            let answer = server.save_vpn_file(token, file).await;

            assert_eq!(answer.status, status);
            assert!(answer.headers.contains_key(header::SET_COOKIE), "{status}");
            assert_eq!(answer.token(), token);
        }
    }
}

mod idle_29_days {
    use super::*;

    #[tokio::test]
    async fn moves_end() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.age_sessions(29 * DAY);
        let start = now();

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::OK);
        assert!(server.sessions()[0]["last_visit"].as_u64().unwrap() >= start);
        assert_eq!(
            account.headers[header::SET_COOKIE],
            login.headers[header::SET_COOKIE]
        );
    }
}

mod last_minute_of_30_days {
    use super::*;

    #[tokio::test]
    async fn moves_end() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.age_sessions(30 * DAY - 60);

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::OK);
        assert!(account.headers.contains_key(header::SET_COOKIE));
    }
}

mod idle_30_days {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.age_sessions(30 * DAY);

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::UNAUTHORIZED);
        assert!(server.sessions().is_empty());
    }
}

// the system time can be set back after a visit
mod last_visit_in_future {
    use super::*;

    #[tokio::test]
    async fn moves_end_back() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        server.set_last_visit(now() + 2 * DAY);

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::OK);
        assert!(server.sessions()[0]["last_visit"].as_u64().unwrap() <= now());
    }

    #[tokio::test]
    async fn ends_after_30_days() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;

        for last_visit in [now() + 31 * DAY, u64::MAX] {
            let before = fs::read(server.sessions_file()).unwrap();
            server.set_last_visit(last_visit);

            let account = server.show_account(login.token()).await;

            assert_eq!(account.status, StatusCode::UNAUTHORIZED, "{last_visit}");
            fs::write(server.sessions_file(), before).unwrap();
        }
    }
}

mod ended_sessions {
    use super::*;

    #[tokio::test]
    async fn are_removed() {
        let server = Server::with_account().await;
        server.log_in("ada", PASSWORD).await;
        server.age_sessions(30 * DAY);

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(server.sessions().len(), 1);
        assert!(server.has_session(login.token()));
    }
}

mod deleted_account {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        fs::write(server.accounts_file(), "[]").unwrap();

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::UNAUTHORIZED);
        assert!(!server.has_session(login.token()));
    }
}

mod account_created_again {
    use super::*;

    #[tokio::test]
    async fn returns_401_for_old_session() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        fs::write(server.accounts_file(), "[]").unwrap();
        add_link(server.data_dir.path(), "code");
        let created = server.create("code", "ada", PASSWORD).await;
        assert_eq!(created.status, StatusCode::CREATED);

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::UNAUTHORIZED);
        assert!(!server.has_session(login.token()));
    }
}

mod changed_admin {
    use super::*;

    #[tokio::test]
    async fn is_shown_at_once() {
        let server = Server::with_account().await;
        let login = server.log_in("ada", PASSWORD).await;
        let mut accounts = server.accounts();
        accounts[0]["admin"] = json!(false);
        fs::write(server.accounts_file(), json!(accounts).to_string()).unwrap();

        let account = server.show_account(login.token()).await;

        assert_eq!(account.body, r#"{"name":"ada","admin":false}"#);
    }
}
