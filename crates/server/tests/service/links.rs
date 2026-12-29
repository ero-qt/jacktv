use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use axum::http::{StatusCode, header};
use serde_json::json;
use server::LINKS_DIR;
use tempfile::tempdir;

use super::{Answer, add_link, get, link_file, post};

async fn check(data_dir: &Path, code: &str) -> Answer {
    let app = server::app(data_dir.to_path_buf());

    post(&app, "/api/links/check", json!({ "code": code })).await
}

mod valid_link {
    use super::*;

    #[tokio::test]
    async fn returns_204() {
        let data_dir = tempdir().unwrap();
        add_link(data_dir.path(), "code");

        let first = check(data_dir.path(), "code").await;
        let second = check(data_dir.path(), "code").await;

        assert_eq!(first.status, StatusCode::NO_CONTENT);
        assert_eq!(second.status, StatusCode::NO_CONTENT);
        assert!(link_file(data_dir.path(), "code").exists());
    }
}

mod known_code {
    use super::*;

    #[tokio::test]
    async fn matches_sha256_name() {
        let data_dir = tempdir().unwrap();
        let links_dir = data_dir.path().join(LINKS_DIR);
        fs::create_dir(&links_dir).unwrap();
        fs::write(
            links_dir.join("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            "",
        )
        .unwrap();

        let answer = check(data_dir.path(), "abc").await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }
}

mod unknown_code {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let data_dir = tempdir().unwrap();
        let without_links_dir = tempdir().unwrap();
        add_link(data_dir.path(), "code");

        for data_dir in [
            data_dir.path(),
            without_links_dir.path(),
            &without_links_dir.path().join("missing"),
        ] {
            let answer = check(data_dir, "unknown").await;

            assert_eq!(
                answer.status,
                StatusCode::NOT_FOUND,
                "{}",
                data_dir.display()
            );
            // checks the header too because an unknown address also returns 404
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }
    }
}

mod links_dir_locked {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let data_dir = tempdir().unwrap();
        add_link(data_dir.path(), "code");
        let links_dir = data_dir.path().join(LINKS_DIR);
        fs::set_permissions(&links_dir, Permissions::from_mode(0o000)).unwrap();

        // skips the check for root because file modes don't stop root
        if fs::read_dir(&links_dir).is_ok() {
            return;
        }

        let answer = check(data_dir.path(), "code").await;
        // unlocks the folder because `tempdir` can't delete locked folders
        fs::set_permissions(&links_dir, Permissions::from_mode(0o700)).unwrap();

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(answer.body, "");
    }
}

mod hash_as_code {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let data_dir = tempdir().unwrap();
        add_link(data_dir.path(), "code");
        let file = link_file(data_dir.path(), "code");
        let hash = file.file_name().unwrap().to_str().unwrap();

        let answer = check(data_dir.path(), hash).await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
}

mod malformed_body {
    use super::*;

    #[tokio::test]
    async fn returns_empty_body() {
        let data_dir = tempdir().unwrap();
        let app = server::app(data_dir.path().to_path_buf());
        let too_long = "a".repeat(3_000_000);

        for (body, status) in [
            (r#""1234567""#, 422),
            (r#"{"code":1234567}"#, 422),
            (r#"{"code":"\ud800"}"#, 400),
            (r#"{"code":"1234567"#, 400),
            (&json!({ "code": too_long }).to_string(), 413),
        ] {
            for address in ["/api/links/check", "/api/accounts"] {
                let answer = post(&app, address, body).await;

                assert_eq!(answer.status, status, "{address}");
                assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
                assert_eq!(answer.body, "");
            }
        }
    }
}

mod wrong_method {
    use super::*;

    #[tokio::test]
    async fn is_not_cached() {
        for address in ["/api/links/check", "/api/accounts"] {
            let answer = get(Path::new(""), address).await;

            assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }
    }
}

mod unknown_api_address {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let app = server::app(PathBuf::new());

        for address in ["/api", "/api/", "/api/unknown", "/api/links/unknown"] {
            for answer in [
                get(Path::new(""), address).await,
                post(&app, address, "").await,
            ] {
                assert_eq!(answer.status, StatusCode::NOT_FOUND, "{address}");
                assert_eq!(
                    answer.headers[header::CACHE_CONTROL],
                    "no-store",
                    "{address}"
                );
            }
        }
    }
}

mod any_answer {
    use super::*;

    #[tokio::test]
    async fn is_not_cached() {
        let data_dir = tempdir().unwrap();
        add_link(data_dir.path(), "first");
        add_link(data_dir.path(), "second");
        let app = server::app(data_dir.path().to_path_buf());
        let account = |code, password| json!({ "code": code, "name": "ada", "password": password });

        for (address, body, status) in [
            (
                "/api/links/check",
                json!({ "code": "first" }).to_string(),
                204,
            ),
            (
                "/api/links/check",
                json!({ "code": "unknown" }).to_string(),
                404,
            ),
            ("/api/links/check", r#"{"code":"#.to_owned(), 400),
            ("/api/accounts", account("first", "short").to_string(), 422),
            (
                "/api/accounts",
                account("first", "long enough password").to_string(),
                201,
            ),
            (
                "/api/accounts",
                account("second", "long enough password").to_string(),
                409,
            ),
        ] {
            let answer = post(&app, address, body).await;

            assert_eq!(answer.status, status, "{address}");
            assert_eq!(
                answer.headers[header::CACHE_CONTROL],
                "no-store",
                "{status}"
            );
        }
    }
}
