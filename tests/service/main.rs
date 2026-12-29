mod page;
mod state;

use std::path::Path;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use tower::ServiceExt;

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn get(data_dir: &Path, address: &str) -> Answer {
    get_from(jacktv::app(data_dir.to_path_buf()), address).await
}

async fn get_from(app: Router, address: &str) -> Answer {
    let request = Request::get(address).body(Body::empty()).unwrap();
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
