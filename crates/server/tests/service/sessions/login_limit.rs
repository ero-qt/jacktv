use std::{fs, future::ready, time::Duration};

use axum::{
    body::Body,
    http::{HeaderValue, Request, StatusCode, header},
};
use serde_json::json;
use tokio::{
    task::JoinSet,
    time::{Instant, advance},
};

use super::WRONG_PASSWORD;
use crate::{Answer, PASSWORD, Server, add_link, send, start_app};

const ADDRESS: &str = "192.0.2.1";
const OTHER_ADDRESS: &str = "192.0.2.2";

fn login_request(forwarded_for: &[&str], password: &str) -> Request<Body> {
    login_request_as("ada", forwarded_for, password)
}

fn login_request_as(name: &str, forwarded_for: &[&str], password: &str) -> Request<Body> {
    let login = json!({ "name": name, "password": password });
    let mut request = Request::post("/api/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(login.to_string()))
        .unwrap();
    for value in forwarded_for {
        request
            .headers_mut()
            .append("x-forwarded-for", HeaderValue::from_str(value).unwrap());
    }

    request
}

impl Server {
    async fn log_in_from(&self, forwarded_for: &[&str], password: &str) -> Answer {
        send(self.app.clone(), login_request(forwarded_for, password)).await
    }

    async fn fail_logins(&self, forwarded_for: &[&str], count: usize) {
        for _ in 0..count {
            let login = self.log_in_from(forwarded_for, WRONG_PASSWORD).await;
            assert_eq!(login.status, StatusCode::UNAUTHORIZED);
        }
    }

    async fn assert_blocked(&self, forwarded_for: &[&str]) {
        let login = self.log_in_from(forwarded_for, PASSWORD).await;

        assert_eq!(login.status, StatusCode::TOO_MANY_REQUESTS);
    }
}

mod ten_wrong_logins {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn blocks_address() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 10).await;
        let start = Instant::now();

        for password in [WRONG_PASSWORD, PASSWORD] {
            let login = server.log_in_from(&[ADDRESS], password).await;

            assert_eq!(login.status, StatusCode::TOO_MANY_REQUESTS);
            // each of the 10 wrong logins took 1 second
            assert_eq!(login.headers[header::RETRY_AFTER], "890");
            assert_eq!(login.body, "");
            assert!(!login.headers.contains_key(header::SET_COOKIE));
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(server.sessions().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn skip_password_check() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 10).await;
        // makes each password check return 500
        fs::write(server.accounts_file(), "broken").unwrap();

        server.assert_blocked(&[ADDRESS]).await;
    }

    #[tokio::test(start_paused = true)]
    async fn keep_other_address_free() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;

        let login = server.log_in_from(&[OTHER_ADDRESS], PASSWORD).await;

        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }

    #[tokio::test(start_paused = true)]
    async fn keep_session() {
        let server = Server::with_account().await;
        let login = server.log_in_from(&[ADDRESS], PASSWORD).await;
        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;

        let account = server.show_account(login.token()).await;

        assert_eq!(account.status, StatusCode::OK);
    }
}

mod different_names {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn share_limit() {
        let server = Server::with_account().await;
        for number in 0..10 {
            let name = format!("unknown {number}");
            let request = login_request_as(&name, &[ADDRESS], PASSWORD);
            let login = send(server.app.clone(), request).await;
            assert_eq!(login.status, StatusCode::UNAUTHORIZED);
        }

        let known = server.log_in_from(&[ADDRESS], PASSWORD).await;
        let request = login_request_as("unknown", &[ADDRESS], PASSWORD);
        let unknown = send(server.app.clone(), request).await;

        assert_eq!(known.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(unknown.status, known.status);
        assert_eq!(unknown.headers, known.headers);
        assert_eq!(unknown.body, known.body);
    }
}

mod blocked_address {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn creates_account() {
        let server = Server::with_account().await;
        server.fail_logins(&[], 10).await;
        server.assert_blocked(&[]).await;
        add_link(server.data_dir.path(), "second");

        let created = server.create("second", "grace", PASSWORD).await;

        assert_eq!(created.status, StatusCode::CREATED);
        let account = server.show_account(created.token()).await;
        assert_eq!(account.status, StatusCode::OK);
    }
}

mod tries_while_blocked {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn do_not_extend_block() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 10).await;
        for _ in 0..20 {
            server.assert_blocked(&[ADDRESS]).await;
        }

        // the first wrong login was 10 seconds ago
        advance(Duration::from_secs(890)).await;
        let login = server.log_in_from(&[ADDRESS], PASSWORD).await;

        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }
}

mod oldest_wrong_login_expired {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn allows_1_try() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 1).await;
        advance(Duration::from_mins(5)).await;
        server.fail_logins(&[ADDRESS], 9).await;

        // the first wrong login was 310 seconds ago
        advance(Duration::from_secs(589)).await;
        let login = server.log_in_from(&[ADDRESS], WRONG_PASSWORD).await;
        assert_eq!(login.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(login.headers[header::RETRY_AFTER], "1");

        advance(Duration::from_millis(999)).await;
        let login = server.log_in_from(&[ADDRESS], WRONG_PASSWORD).await;
        assert_eq!(login.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(login.headers[header::RETRY_AFTER], "1");

        advance(Duration::from_millis(1)).await;
        server.fail_logins(&[ADDRESS], 1).await;
        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod right_login {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_count() {
        let server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 9).await;

        for _ in 0..2 {
            let login = server.log_in_from(&[ADDRESS], PASSWORD).await;
            assert_eq!(login.status, StatusCode::NO_CONTENT);
        }

        server.fail_logins(&[ADDRESS], 1).await;
        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod forged_addresses {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn do_not_give_new_tries() {
        let server = Server::with_account().await;
        for last_byte in 10..15 {
            let forged = format!("192.0.2.{last_byte}");
            server.fail_logins(&[&forged, ADDRESS], 1).await;
            server
                .fail_logins(&[&format!("{forged}, {ADDRESS}")], 1)
                .await;
        }

        server.assert_blocked(&["192.0.2.15", ADDRESS]).await;
    }
}

mod no_valid_address {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn shares_1_limit() {
        let server = Server::with_account().await;
        server.fail_logins(&[], 5).await;
        for header in ["", "unknown", "192.0.2.1:80", "192.0.2.1,", "-1"] {
            server.fail_logins(&[header], 1).await;
        }

        server.assert_blocked(&[]).await;
        server.assert_blocked(&["garbage"]).await;
    }
}

mod twenty_logins_at_once {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn get_10_password_checks() {
        let server = Server::with_account().await;

        let mut logins = JoinSet::new();
        for _ in 0..20 {
            let request = login_request(&[ADDRESS], WRONG_PASSWORD);
            logins.spawn(send(server.app.clone(), request));
        }
        let answers = logins.join_all().await;

        let count = |status| {
            let with_status = answers.iter().filter(|answer| answer.status == status);
            with_status.count()
        };
        assert_eq!(count(StatusCode::UNAUTHORIZED), 10);
        assert_eq!(count(StatusCode::TOO_MANY_REQUESTS), 10);
    }
}

mod dropped_wrong_logins {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn count() {
        let server = Server::with_account().await;

        // polls each login once and drops it while the password is hashed
        for _ in 0..10 {
            tokio::select! {
                biased;
                _ = server.log_in_from(&[ADDRESS], WRONG_PASSWORD) => panic!("finished in 1 poll"),
                () = ready(()) => {}
            }
        }

        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod malformed_logins {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn do_not_count() {
        let server = Server::with_account().await;

        for _ in 0..11 {
            let mut request = login_request(&[ADDRESS], PASSWORD);
            *request.body_mut() = Body::from("{");
            let login = send(server.app.clone(), request).await;
            assert_eq!(login.status, StatusCode::BAD_REQUEST);
        }

        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod broken_sessions_file {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn does_not_count() {
        let server = Server::with_account().await;
        fs::write(server.sessions_file(), "broken").unwrap();

        for _ in 0..11 {
            let login = server.log_in_from(&[ADDRESS], PASSWORD).await;
            assert_eq!(login.status, StatusCode::INTERNAL_SERVER_ERROR);
        }

        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod internal_errors {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn do_not_count() {
        let server = Server::with_account().await;
        let accounts = fs::read(server.accounts_file()).unwrap();
        fs::write(server.accounts_file(), "broken").unwrap();

        for _ in 0..11 {
            let login = server.log_in_from(&[ADDRESS], PASSWORD).await;
            assert_eq!(login.status, StatusCode::INTERNAL_SERVER_ERROR);
        }

        fs::write(server.accounts_file(), accounts).unwrap();
        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;
    }
}

mod restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn resets_count() {
        let mut server = Server::with_account().await;
        server.fail_logins(&[ADDRESS], 10).await;
        server.assert_blocked(&[ADDRESS]).await;

        server.app = start_app(server.data_dir.path());

        let login = server.log_in_from(&[ADDRESS], PASSWORD).await;
        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }
}
