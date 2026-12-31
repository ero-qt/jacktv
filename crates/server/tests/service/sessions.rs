mod lifetime;
mod login;
mod login_limit;
mod storage;

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use server::SESSIONS_FILE;

use super::{Answer, PASSWORD, SESSION_COOKIE, Server, post, read_list, send, sha256_hex};

const WRONG_PASSWORD: &str = "wrong password";
const DAY: u64 = 24 * 60 * 60;

impl Server {
    /// Creates the admin `ada` without a session.
    async fn with_account() -> Self {
        let server = Self::with_links(&["code"]);
        let created = server.create("code", "ada", PASSWORD).await;
        assert_eq!(created.status, StatusCode::CREATED);
        fs::write(server.sessions_file(), "[]").unwrap();
        server
    }

    async fn log_in(&self, name: &str, password: &str) -> Answer {
        let login = json!({ "name": name, "password": password });

        post(&self.app, "/api/login", login).await
    }

    async fn log_in_again(&self, token: &str, password: &str) -> Answer {
        let login = json!({ "name": "ada", "password": password });

        self.post_with_cookie("/api/login", token, login).await
    }

    async fn post_with_cookie(&self, address: &str, token: &str, body: Value) -> Answer {
        let request = Request::post(address)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .body(Body::from(body.to_string()))
            .unwrap();

        send(self.app.clone(), request).await
    }

    async fn show_account_with_cookies(&self, cookies: &str) -> Answer {
        let request = Request::get("/api/me")
            .header(header::COOKIE, cookies)
            .body(Body::empty())
            .unwrap();

        send(self.app.clone(), request).await
    }

    pub(crate) async fn log_out(&self, token: &str) -> Answer {
        let request = Request::post("/api/logout")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .body(Body::empty())
            .unwrap();

        send(self.app.clone(), request).await
    }

    fn sessions_file(&self) -> PathBuf {
        self.data_dir.path().join(SESSIONS_FILE)
    }

    fn temporary_sessions_file(&self) -> PathBuf {
        self.data_dir.path().join(format!("{SESSIONS_FILE}.new"))
    }

    fn sessions(&self) -> Vec<Value> {
        read_list(&self.sessions_file())
    }

    fn has_session(&self, token: &str) -> bool {
        let token_hash = sha256_hex(token);

        self.sessions()
            .iter()
            .any(|session| session["token_hash"] == token_hash)
    }

    /// Moves the last visit of all sessions into the past.
    fn age_sessions(&self, seconds: u64) {
        self.set_last_visit(now() - seconds);
    }

    fn set_last_visit(&self, last_visit: u64) {
        let mut sessions = self.sessions();
        for session in &mut sessions {
            session["last_visit"] = json!(last_visit);
        }
        fs::write(self.sessions_file(), serde_json::to_vec(&sessions).unwrap()).unwrap();
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
