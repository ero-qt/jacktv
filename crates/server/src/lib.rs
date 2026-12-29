mod accounts;
mod links;
mod page;

use std::{io, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    middleware::map_response,
    response::{self, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use tokio::task::spawn_blocking;

pub use accounts::ACCOUNTS_FILE;
use accounts::{AccountError, Accounts};
pub use links::LINKS_DIR;
use page::show_file;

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
    let api = Router::new()
        .route("/links/check", post(check_link))
        .route("/accounts", post(create_account))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(map_response(forbid_caching))
        .with_state(Arc::new(Accounts::new(data_dir)));

    Router::new()
        // uses `nest_service` because `nest` leaves `/api/` to the page
        .nest_service("/api", api)
        .fallback(get(show_file))
        .layer(map_response(restrict_browser))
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

async fn forbid_caching(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize)]
struct Link {
    code: String,
}

async fn check_link(
    State(accounts): State<Arc<Accounts>>,
    link: Result<Json<Link>, JsonRejection>,
) -> response::Result<StatusCode> {
    let link = read_body(link)?;
    run_blocking(move || accounts.check_link(&link.code)).await?;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NewAccount {
    code: String,
    name: String,
    password: String,
}

async fn create_account(
    State(accounts): State<Arc<Accounts>>,
    account: Result<Json<NewAccount>, JsonRejection>,
) -> response::Result<StatusCode> {
    let account = read_body(account)?;
    run_blocking(move || accounts.create(&account.code, &account.name, &account.password)).await?;

    Ok(StatusCode::CREATED)
}

fn read_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, StatusCode> {
    // drops the text of the rejection because it can repeat the code or password
    body.map(|Json(value)| value)
        .map_err(|rejection| rejection.status())
}

async fn run_blocking(
    work: impl FnOnce() -> Result<(), AccountError> + Send + 'static,
) -> Result<(), AccountError> {
    spawn_blocking(work).await.map_err(io::Error::from)?
}

impl IntoResponse for AccountError {
    fn into_response(self) -> Response {
        match self {
            Self::InvalidLink => StatusCode::NOT_FOUND.into_response(),
            Self::WrongInput { name, password } => {
                let wrong: Vec<&str> = [("name", name), ("password", password)]
                    .into_iter()
                    .filter_map(|(field, is_wrong)| is_wrong.then_some(field))
                    .collect();

                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({ "wrong": wrong })),
                )
                    .into_response()
            }
            Self::NameTaken => StatusCode::CONFLICT.into_response(),
            Self::Internal(error) => {
                eprintln!("can't check the link or create the account: {error}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}
