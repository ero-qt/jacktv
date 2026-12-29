mod accounts;
mod links;
mod page;

use std::{
    fs,
    path::{Path, PathBuf},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use jacktv::LINKS_DIR;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn get(data_dir: &Path, address: &str) -> Answer {
    let request = Request::get(address).body(Body::empty()).unwrap();

    send(jacktv::app(data_dir.to_path_buf()), request).await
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

fn link_file(data_dir: &Path, code: &str) -> PathBuf {
    let hash: String = Sha256::digest(code)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    data_dir.join(LINKS_DIR).join(hash)
}

fn add_link(data_dir: &Path, code: &str) {
    fs::create_dir_all(data_dir.join(LINKS_DIR)).unwrap();
    fs::write(link_file(data_dir, code), "").unwrap();
}
