mod accounts;
mod links;
mod page;
mod sessions;
mod vpn;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use serde_json::{Value, json};
use server::{ACCOUNTS_FILE, LINKS_DIR};
use sha2::{Digest, Sha256};
use tempfile::{TempDir, tempdir};
use tower::ServiceExt;

const PASSWORD: &str = "long enough password";
const SESSION_COOKIE: &str = "__Host-jacktv";

struct Server {
    data_dir: TempDir,
    app: Router,
}

impl Server {
    fn with_links(codes: &[&str]) -> Self {
        let data_dir = tempdir().unwrap();
        for code in codes {
            add_link(data_dir.path(), code);
        }
        let app = server::app(data_dir.path().to_path_buf());

        Self { data_dir, app }
    }

    async fn create(&self, code: &str, name: &str, password: &str) -> Answer {
        let account = json!({ "code": code, "name": name, "password": password });

        post(&self.app, "/api/accounts", account).await
    }

    async fn show_account(&self, token: &str) -> Answer {
        let request = Request::get("/api/me")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .body(Body::empty())
            .unwrap();

        send(self.app.clone(), request).await
    }

    fn accounts_file(&self) -> PathBuf {
        self.data_dir.path().join(ACCOUNTS_FILE)
    }

    fn accounts(&self) -> Vec<Value> {
        read_list(&self.accounts_file())
    }
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn token(&self) -> &str {
        self.headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .strip_prefix(SESSION_COOKIE)
            .and_then(|cookie| cookie.strip_prefix('='))
            .and_then(|cookie| cookie.split(';').next())
            .unwrap()
    }
}

async fn get(data_dir: &Path, address: &str) -> Answer {
    let request = Request::get(address).body(Body::empty()).unwrap();

    send(server::app(data_dir.to_path_buf()), request).await
}

async fn post(app: &Router, address: &str, body: impl ToString) -> Answer {
    let request = Request::post(address)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();

    send(app.clone(), request).await
}

async fn send(app: Router, request: Request<Body>) -> Answer {
    let response = app.oneshot(request).await.unwrap();

    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();

    Answer {
        status: parts.status,
        headers: parts.headers,
        body: String::from_utf8(body.to_vec()).unwrap(),
    }
}

async fn get_ok(data_dir: &Path, address: &str) -> Answer {
    let answer = get(data_dir, address).await;
    assert_eq!(answer.status, StatusCode::OK);
    answer
}

fn read_list(file: &Path) -> Vec<Value> {
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

fn mode(file: &Path) -> u32 {
    fs::metadata(file).unwrap().permissions().mode() & 0o777
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn link_file(data_dir: &Path, code: &str) -> PathBuf {
    data_dir.join(LINKS_DIR).join(sha256_hex(code))
}

fn add_link(data_dir: &Path, code: &str) {
    fs::create_dir_all(data_dir.join(LINKS_DIR)).unwrap();
    fs::write(link_file(data_dir, code), "").unwrap();
}
