mod page;
mod state;

use std::path::PathBuf;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    middleware::map_response,
    response::{IntoResponse, Response},
    routing::get,
};

use page::show_file;
pub use state::CODE_HASH_FILE;
use state::{SetupState, read_stage};

// sets `base-uri`, `form-action` and `frame-ancestors` too because they don't fall back to
// `default-src`
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; \
    connect-src 'self'; \
    script-src 'self'; \
    style-src 'self'; \
    base-uri 'none'; \
    form-action 'none'; \
    frame-ancestors 'none'";

pub fn app(data_dir: PathBuf) -> Router {
    Router::new()
        .route("/api/state", get(show_state))
        .fallback(get(show_file))
        .layer(map_response(restrict_browser))
        .with_state(data_dir)
}

async fn restrict_browser(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn show_state(State(data_dir): State<PathBuf>) -> Result<impl IntoResponse, StatusCode> {
    let stage = read_stage(&data_dir).map_err(|error| {
        eprintln!(
            "can't read the stage from '{}': {error}",
            data_dir.display()
        );
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(SetupState { stage }),
    ))
}
