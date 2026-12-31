use std::{
    cell::Cell,
    env,
    fs::{self, Permissions},
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
};

use axum::http::{StatusCode, header};
use serde_json::json;

use super::{DAY, now};
use crate::{PASSWORD, Server, mode, sha256_hex};

/// Checks that no address works or changes anything while the sessions can't be read.
async fn assert_all_return_500(server: &Server) {
    let token = "0".repeat(64);

    for answer in [
        server.log_in("ada", PASSWORD).await,
        server.show_account(&token).await,
        server.log_out(&token).await,
    ] {
        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(answer.body, "");
        assert!(!answer.headers.contains_key(header::SET_COOKIE));
    }
}

mod broken_sessions_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_account().await;

        for broken in [
            "{",
            "",
            "null",
            r#"[{"token_hash":"0"}]"#,
            r#"[{"token_hash":"0","account":"0","last_visit":-1}]"#,
            r#"[{"token_hash":"0","account":"0","last_visit":"1"}]"#,
        ] {
            fs::write(server.sessions_file(), broken).unwrap();

            assert_all_return_500(&server).await;

            assert_eq!(fs::read_to_string(server.sessions_file()).unwrap(), broken);
        }
    }
}

mod secrets {
    use super::*;

    const SECRET: &str = "0123456789abcdef";

    #[tokio::test]
    async fn stay_out_of_answers() {
        let server = Server::with_account().await;

        let broken = json!([{ "token_hash": "", "account": "", "last_visit": SECRET }]);
        fs::write(server.sessions_file(), broken.to_string()).unwrap();
        let account = server.show_account(SECRET).await;

        let broken = json!([{ "name": "", "admin": SECRET }]);
        fs::write(server.accounts_file(), broken.to_string()).unwrap();
        let login = server.log_in(SECRET, SECRET).await;

        for answer in [account, login] {
            assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(answer.body, "");
        }
    }

    // runs the test above in its own process because a test can't read its own log
    #[test]
    fn stay_out_of_log() {
        let test = "sessions::storage::secrets::stay_out_of_answers";

        let output = Command::new(env::current_exe().unwrap())
            .args([test, "--exact", "--nocapture"])
            .output()
            .unwrap();

        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        assert_eq!(log.matches("' is broken at line 1, column ").count(), 2);
        assert_eq!(log.lines().count(), 2, "{log}");
        assert!(!log.contains(SECRET), "{log}");
    }
}

mod unreadable_sessions_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_account().await;
        fs::set_permissions(server.sessions_file(), Permissions::from_mode(0o000)).unwrap();

        // skips the check for root because file modes don't stop root
        if fs::read(server.sessions_file()).is_ok() {
            return;
        }

        assert_all_return_500(&server).await;
    }
}

mod dangling_sessions_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_account().await;
        fs::remove_file(server.sessions_file()).unwrap();
        symlink("missing.json", server.sessions_file()).unwrap();

        assert_all_return_500(&server).await;

        assert!(server.sessions_file().is_symlink());
    }
}

mod broken_accounts_file {
    use super::*;

    #[tokio::test]
    async fn login_returns_500() {
        let server = Server::with_account().await;
        fs::write(server.accounts_file(), "{").unwrap();

        let login = server.log_in("ada", PASSWORD).await;

        assert_eq!(login.status, StatusCode::INTERNAL_SERVER_ERROR);
    }
}

mod new_account_without_session {
    use super::*;

    #[tokio::test]
    async fn can_log_in_later() {
        let server = Server::with_links(&["code"]);
        fs::write(server.sessions_file(), "{").unwrap();

        let created = server.create("code", "ada", PASSWORD).await;

        assert_eq!(created.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!created.headers.contains_key(header::SET_COOKIE));
        fs::remove_file(server.sessions_file()).unwrap();
        let login = server.log_in("ada", PASSWORD).await;
        assert_eq!(login.status, StatusCode::NO_CONTENT);
    }
}

mod failed_save {
    use super::*;

    #[tokio::test]
    async fn keeps_sessions() {
        let server = Server::with_account().await;
        let old = server.log_in("ada", PASSWORD).await;
        let before = fs::read(server.sessions_file()).unwrap();
        // a folder can't be replaced by the temporary file, not even by root
        fs::create_dir(server.temporary_sessions_file()).unwrap();

        for answer in [
            server.log_in_again(old.token(), PASSWORD).await,
            server.log_out(old.token()).await,
        ] {
            assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
            assert!(!answer.headers.contains_key(header::SET_COOKIE));
        }
        assert_eq!(fs::read(server.sessions_file()).unwrap(), before);
    }
}

mod temporary_file_left {
    use super::*;

    #[tokio::test]
    async fn is_replaced() {
        let server = Server::with_account().await;
        fs::write(server.temporary_sessions_file(), "[{").unwrap();
        fs::set_permissions(
            server.temporary_sessions_file(),
            Permissions::from_mode(0o644),
        )
        .unwrap();

        let login = server.log_in("ada", PASSWORD).await;

        assert!(server.has_session(login.token()));
        assert_eq!(mode(&server.sessions_file()), 0o600);
    }
}

mod logins_and_logouts_at_once {
    use super::*;

    #[tokio::test]
    async fn keep_new_sessions() {
        let server = Server::with_account().await;
        let old_tokens: Vec<_> = (0..1000).map(|number| number.to_string()).collect();
        let old_sessions: Vec<_> = old_tokens
            .iter()
            .map(|token| {
                json!({ "token_hash": sha256_hex(token), "account": "0", "last_visit": now() })
            })
            .collect();
        fs::write(server.sessions_file(), json!(old_sessions).to_string()).unwrap();

        let logins_done = Cell::new(false);
        let log_in = async || {
            let logins = tokio::join!(
                server.log_in("ada", PASSWORD),
                server.log_in("ada", PASSWORD),
                server.log_in("ada", PASSWORD),
                server.log_in("ada", PASSWORD),
            );
            logins_done.set(true);
            <[_; 4]>::from(logins)
        };
        // logs out without a pause because a login only writes for a moment after its hash
        let log_out = async || {
            let mut logouts = 0;
            for token in &old_tokens {
                if logins_done.get() {
                    break;
                }
                let logout = server.log_out(token).await;
                assert_eq!(logout.status, StatusCode::NO_CONTENT);
                logouts += 1;
            }
            logouts
        };
        let (logins, logouts) = tokio::join!(log_in(), log_out());

        for login in logins {
            assert_eq!(login.status, StatusCode::NO_CONTENT);
            assert!(server.has_session(login.token()));
        }
        assert_eq!(server.sessions().len(), 1000 - logouts + 4);
    }
}

mod visit_and_logout_at_once {
    use super::*;

    #[tokio::test]
    async fn end_session() {
        let server = Server::with_account().await;
        let kept = server.log_in("ada", PASSWORD).await;
        let ended = server.log_in("ada", PASSWORD).await;
        server.age_sessions(2 * DAY);
        let before = fs::read(server.sessions_file()).unwrap();

        // repeats the race because the visit and the logout run in either order
        for _ in 0..50 {
            fs::write(server.sessions_file(), &before).unwrap();

            let (_, logout, visit) = tokio::join!(
                server.show_account(ended.token()),
                server.log_out(ended.token()),
                server.show_account(kept.token()),
            );

            assert_eq!(logout.status, StatusCode::NO_CONTENT);
            assert_eq!(visit.status, StatusCode::OK);
            assert!(!server.has_session(ended.token()));
            assert!(server.has_session(kept.token()));
        }
    }
}
