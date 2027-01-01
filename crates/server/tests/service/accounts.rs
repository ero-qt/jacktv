use std::{
    fs::{self, Permissions},
    future::ready,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::http::{StatusCode, header};
use serde_json::{Value, json};
use server::{ACCOUNTS_FILE, LINKS_DIR};

use super::{PASSWORD, Server, add_link, link_file, mode, post};

impl Server {
    async fn check(&self, code: &str) -> StatusCode {
        post(&self.app, "/api/links/check", json!({ "code": code }))
            .await
            .status
    }

    fn temporary_file(&self) -> PathBuf {
        self.data_dir.path().join(format!("{ACCOUNTS_FILE}.new"))
    }

    fn has_link(&self, code: &str) -> bool {
        link_file(self.data_dir.path(), code).exists()
    }
}

fn verifies(account: &Value, password: impl AsRef<[u8]>) -> bool {
    let hash = PasswordHash::new(account["password_hash"].as_str().unwrap()).unwrap();

    Argon2::default()
        .verify_password(password.as_ref(), &hash)
        .is_ok()
}

mod valid_link {
    use super::*;

    #[tokio::test]
    async fn creates_admin() {
        let server = Server::with_links(&["code"]);

        let answer = server.create("code", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::CREATED);
        assert_eq!(answer.body, "");
        let accounts = server.accounts();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["name"], "ada");
        assert_eq!(accounts[0]["admin"], true);
    }

    #[tokio::test]
    async fn logs_in() {
        let server = Server::with_links(&["code"]);

        let created = server.create("code", "ada", PASSWORD).await;
        let account = server.show_account(created.token()).await;

        assert_eq!(account.status, StatusCode::OK);
        assert_eq!(account.body, r#"{"name":"ada","admin":true}"#);
        assert_eq!(
            created.headers[header::SET_COOKIE],
            format!(
                "__Host-jacktv={}; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age=2592000",
                created.token()
            )
        );
    }

    #[tokio::test]
    async fn uses_up_link() {
        let server = Server::with_links(&["code"]);

        let first = server.create("code", "ada", PASSWORD).await;
        let second = server.create("code", "grace", PASSWORD).await;

        assert_eq!(first.status, StatusCode::CREATED);
        assert_eq!(second.status, StatusCode::NOT_FOUND);
        assert!(!server.has_link("code"));
        assert_eq!(server.accounts().len(), 1);
    }

    #[tokio::test]
    async fn stores_argon2id() {
        let server = Server::with_links(&["code"]);
        server.create("code", "ada", PASSWORD).await;

        let accounts = server.accounts();
        let hash = accounts[0]["password_hash"].as_str().unwrap();
        let (salt, tag) = hash
            .strip_prefix("$argon2id$v=19$m=65536,t=3,p=4$")
            .unwrap()
            .split_once('$')
            .unwrap();

        // 128 and 256 bits as base64 without padding
        assert_eq!(salt.len(), 22);
        assert_eq!(tag.len(), 43);
    }

    #[tokio::test]
    async fn keeps_file_private() {
        let server = Server::with_links(&["code"]);
        server.create("code", "ada", PASSWORD).await;

        assert_eq!(mode(&server.accounts_file()), 0o600);
        assert!(!server.temporary_file().exists());
    }
}

mod second_account {
    use super::*;

    #[tokio::test]
    async fn is_not_admin() {
        let server = Server::with_links(&["first", "second"]);
        server.create("first", "grace", PASSWORD).await;
        server.create("second", "ada", PASSWORD).await;

        let accounts = server.accounts();

        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0]["name"], "grace");
        assert_eq!(accounts[0]["admin"], true);
        assert_eq!(accounts[1]["name"], "ada");
        assert_eq!(accounts[1]["admin"], false);
    }

    #[tokio::test]
    async fn is_logged_in_as_itself() {
        let server = Server::with_links(&["first", "second"]);
        server.create("first", "grace", PASSWORD).await;

        let created = server.create("second", "ada", PASSWORD).await;
        let account = server.show_account(created.token()).await;

        assert_eq!(account.body, r#"{"name":"ada","admin":false}"#);
    }
}

mod unknown_code {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let server = Server::with_links(&["code"]);

        let answer = server.create("unknown", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        // checks the header too because an unknown address also returns 404
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(answer.body, "");
        assert!(!server.accounts_file().exists());
    }
}

mod code_with_path {
    use super::*;

    fn listing(folder: &Path) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        paths
    }

    #[tokio::test]
    async fn returns_404() {
        let server = Server::with_links(&["code"]);
        let links_dir = server.data_dir.path().join(LINKS_DIR);
        let before = (listing(server.data_dir.path()), listing(&links_dir));

        for code in ["../accounts.json", "..", "/etc/passwd", ""] {
            let answer = server.create(code, "ada", PASSWORD).await;

            assert_eq!(answer.status, StatusCode::NOT_FOUND, "{code}");
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }

        let after = (listing(server.data_dir.path()), listing(&links_dir));
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn is_only_hashed() {
        let server = Server::with_links(&["../accounts.json"]);

        let answer = server.create("../accounts.json", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::CREATED);
    }
}

mod short_password {
    use super::*;

    #[tokio::test]
    async fn returns_422() {
        let server = Server::with_links(&["code"]);

        // the emoji are 44 bytes
        for password in ["11 letters.", &"🎬".repeat(11)] {
            let answer = server.create("code", "ada", password).await;

            assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(answer.body, r#"{"wrong":["password"]}"#);
        }
        assert!(server.has_link("code"));
        assert!(!server.accounts_file().exists());
    }
}

mod password_with_12_characters {
    use super::*;

    #[tokio::test]
    async fn returns_201() {
        let server = Server::with_links(&["code"]);

        let answer = server.create("code", "ada", &"ä".repeat(12)).await;

        assert_eq!(answer.status, StatusCode::CREATED);
    }
}

mod blank_name {
    use super::*;

    #[tokio::test]
    async fn returns_422() {
        let server = Server::with_links(&["code"]);

        for name in ["", "   ", "\t", "\u{a0}\u{3000}"] {
            let answer = server.create("code", name, PASSWORD).await;

            assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(answer.body, r#"{"wrong":["name"]}"#);
        }
        let both = server.create("code", "", "short").await;

        assert_eq!(both.body, r#"{"wrong":["name","password"]}"#);
        assert_eq!(server.check("code").await, StatusCode::NO_CONTENT);
    }
}

mod name_with_spaces {
    use super::*;

    #[tokio::test]
    async fn is_stored_trimmed() {
        let server = Server::with_links(&["code"]);
        server.create("code", " ada ", PASSWORD).await;

        assert_eq!(server.accounts()[0]["name"], "ada");
    }
}

mod long_password {
    use super::*;

    #[tokio::test]
    async fn is_hashed_whole() {
        let server = Server::with_links(&["code"]);
        let password = "ä".repeat(100);
        server.create("code", "ada", &password).await;

        let account = &server.accounts()[0];

        assert!(verifies(account, &password));
        // bcrypt ignores everything after 72 bytes
        assert!(!verifies(account, &password.as_bytes()[..72]));
    }

    #[tokio::test]
    async fn has_no_maximum() {
        let server = Server::with_links(&["code"]);

        let answer = server.create("code", "ada", &"a".repeat(1_000_000)).await;

        assert_eq!(answer.status, StatusCode::CREATED);
    }
}

mod password_with_spaces {
    use super::*;

    #[tokio::test]
    async fn is_not_trimmed() {
        let server = Server::with_links(&["code"]);
        let password = format!("  {PASSWORD} ");
        server.create("code", "ada", &password).await;

        let account = &server.accounts()[0];

        assert!(verifies(account, &password));
        assert!(!verifies(account, PASSWORD));
    }
}

mod taken_name {
    use super::*;

    #[tokio::test]
    async fn returns_409() {
        let server = Server::with_links(&["first", "second"]);
        server.create("first", "ada", PASSWORD).await;
        let before = fs::read(server.accounts_file()).unwrap();

        let taken = server.create("second", "ada", PASSWORD).await;

        assert_eq!(taken.status, StatusCode::CONFLICT);
        assert!(server.has_link("second"));
        assert_eq!(fs::read(server.accounts_file()).unwrap(), before);

        let free = server.create("second", "grace", PASSWORD).await;

        assert_eq!(free.status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn is_compared_trimmed() {
        let server = Server::with_links(&["first", "second"]);
        server.create("first", "ada", PASSWORD).await;

        let answer = server.create("second", " ada\n", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::CONFLICT);
    }
}

mod broken_accounts_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        for broken in ["{", "", "{}", "null", r#"[{"name":"grace"}]"#, "\u{feff}[]"] {
            let server = Server::with_links(&["code"]);
            fs::write(server.accounts_file(), broken).unwrap();

            let answer = server.create("code", "ada", PASSWORD).await;

            assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(answer.body, "");
            for code in ["code", "unknown"] {
                assert_eq!(server.check(code).await, StatusCode::INTERNAL_SERVER_ERROR);
            }
            assert_eq!(fs::read_to_string(server.accounts_file()).unwrap(), broken);
            assert!(server.has_link("code"));
        }
    }
}

mod unreadable_accounts_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_links(&["code"]);
        // a folder can't be read as a file, not even by root
        fs::create_dir(server.accounts_file()).unwrap();

        let answer = server.create("code", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!server.temporary_file().exists());
        assert!(server.has_link("code"));
    }
}

mod dangling_accounts_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let server = Server::with_links(&["code"]);
        symlink("missing.json", server.accounts_file()).unwrap();

        let answer = server.create("code", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(server.accounts_file().is_symlink());
        assert!(server.has_link("code"));
    }
}

mod failed_save {
    use super::*;

    #[tokio::test]
    async fn keeps_link_and_accounts() {
        let server = Server::with_links(&["first", "second"]);
        server.create("first", "ada", PASSWORD).await;
        let before = fs::read(server.accounts_file()).unwrap();
        // a folder can't be replaced by the temporary file, not even by root
        fs::create_dir(server.temporary_file()).unwrap();

        let failed = server.create("second", "grace", PASSWORD).await;

        assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(fs::read(server.accounts_file()).unwrap(), before);

        fs::remove_dir(server.temporary_file()).unwrap();
        let retried = server.create("second", "grace", PASSWORD).await;

        assert_eq!(retried.status, StatusCode::CREATED);
    }
}

mod data_dir_not_synced {
    use super::*;

    #[tokio::test]
    async fn keeps_account() {
        let server = Server::with_links(&["code"]);
        let data_dir = server.data_dir.path();
        // stops the sync because the folder can't be opened, but files in it can be replaced
        fs::set_permissions(data_dir, Permissions::from_mode(0o300)).unwrap();

        // skips the check for root because file modes don't stop root
        if fs::read_dir(data_dir).is_ok() {
            return;
        }

        let first = server.create("code", "ada", PASSWORD).await;
        let second = server.create("code", "grace", PASSWORD).await;
        // unlocks the folder because `tempdir` can't delete locked folders
        fs::set_permissions(data_dir, Permissions::from_mode(0o700)).unwrap();

        assert_eq!(first.status, StatusCode::CREATED);
        assert_eq!(second.status, StatusCode::NOT_FOUND);
        assert_eq!(server.accounts().len(), 1);
        assert!(server.has_link("code"));
    }
}

mod stuck_link_file {
    use super::*;

    #[tokio::test]
    async fn works_once() {
        let server = Server::with_links(&["code"]);
        let links_dir = server.data_dir.path().join(LINKS_DIR);
        fs::set_permissions(&links_dir, Permissions::from_mode(0o500)).unwrap();

        // skips the check for root because file modes don't stop root
        if fs::write(links_dir.join("test"), "").is_ok() {
            return;
        }

        let first = server.create("code", "ada", PASSWORD).await;
        let second = server.create("code", "grace", PASSWORD).await;
        // unlocks the folder because `tempdir` can't delete files in locked folders
        fs::set_permissions(&links_dir, Permissions::from_mode(0o700)).unwrap();

        assert_eq!(first.status, StatusCode::CREATED);
        assert!(server.has_link("code"));
        assert_eq!(second.status, StatusCode::NOT_FOUND);
    }
}

mod dropped_request {
    use super::*;

    #[tokio::test]
    async fn still_creates_account() {
        let server = Server::with_links(&["code"]);

        // polls the request once and drops it while the password is hashed
        tokio::select! {
            biased;
            _ = server.create("code", "ada", PASSWORD) => panic!("finished in 1 poll"),
            () = ready(()) => {}
        }

        let deadline = Instant::now() + Duration::from_secs(60);
        while server.has_link("code") {
            assert!(Instant::now() < deadline, "the link is still there");
            std::thread::yield_now();
        }
        assert_eq!(server.accounts()[0]["name"], "ada");
    }
}

mod same_link_at_once {
    use super::*;

    #[tokio::test]
    async fn creates_1_account() {
        let server = Server::with_links(&["code"]);

        let (first, second) = tokio::join!(
            server.create("code", "ada", PASSWORD),
            server.create("code", "grace", PASSWORD),
        );

        let mut statuses = [first.status, second.status];
        statuses.sort();
        assert_eq!(statuses, [StatusCode::CREATED, StatusCode::NOT_FOUND]);
        assert_eq!(server.accounts().len(), 1);
    }
}

mod same_name_at_once {
    use super::*;

    #[tokio::test]
    async fn keeps_1_link() {
        let server = Server::with_links(&["first", "second"]);

        let (first, second) = tokio::join!(
            server.create("first", "ada", PASSWORD),
            server.create("second", "ada", PASSWORD),
        );

        let mut statuses = [first.status, second.status];
        statuses.sort();
        assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);

        let (used, unused) = if first.status == StatusCode::CREATED {
            ("first", "second")
        } else {
            ("second", "first")
        };
        assert!(!server.has_link(used));
        assert_eq!(server.check(unused).await, StatusCode::NO_CONTENT);
    }
}

mod used_link_file_left {
    use super::*;

    #[tokio::test]
    async fn is_invalid() {
        let server = Server::with_links(&["code"]);
        server.create("code", "ada", PASSWORD).await;
        // same files as after a crash between saving the account and removing the link
        add_link(server.data_dir.path(), "code");

        let answer = server.create("code", "grace", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert_eq!(server.check("code").await, StatusCode::NOT_FOUND);
        assert_eq!(server.accounts().len(), 1);
    }
}

mod temporary_file_left {
    use super::*;

    #[tokio::test]
    async fn is_replaced() {
        let server = Server::with_links(&["code"]);
        fs::write(server.temporary_file(), "[{").unwrap();
        fs::set_permissions(server.temporary_file(), Permissions::from_mode(0o644)).unwrap();

        let answer = server.create("code", "ada", PASSWORD).await;

        assert_eq!(answer.status, StatusCode::CREATED);
        assert_eq!(mode(&server.accounts_file()), 0o600);
        assert_eq!(server.accounts().len(), 1);
    }
}
