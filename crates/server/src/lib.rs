mod accounts;
mod apps;
mod cause;
mod domain;
mod hex;
mod http;
mod install;
mod licenses;
mod links;
mod login_tries;
mod page;
mod private_file;
mod public_ip;
mod report;
mod sessions;
mod setup;
mod system;
mod vpn;

use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        FromRequest, Query, Request, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::map_response,
    response::{self, IntoResponse, Response},
    routing::{get, post, put},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{task::spawn_blocking, time::sleep};

pub use accounts::ACCOUNTS_FILE;
use accounts::{Accounts, Profile};
pub use domain::{Domain, DomainError, parse_domain};
pub use install::{InstallError, install};
pub use licenses::write_license_notices;
pub use links::LINKS_DIR;
use login_tries::{LoginTries, caller_address};
use page::show_file;
pub use public_ip::{PublicIpError, parse_public_ip};
pub use sessions::SESSIONS_FILE;
use sessions::{SESSION_LENGTH, Sessions};
pub use setup::FINISHED_FILE;
use setup::{Setup, SetupStatus};
pub use system::{LocalSystem, System};
pub use vpn::{GLUETUN_FILE, VPN_FILE, VPN_NAME_FILE};
use vpn::{VpnFile, missing_keys};

// browsers only store a `__Host-` cookie if it is `Secure`, has the path `/` and doesn't have
// a domain
const SESSION_COOKIE: &str = "__Host-jacktv";

// sets `base-uri`, `form-action` and `frame-ancestors` too because they don't fall back to
// `default-src`
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; \
    connect-src 'self'; \
    script-src 'self'; \
    style-src 'self'; \
    base-uri 'none'; \
    form-action 'none'; \
    frame-ancestors 'none'";

const WRONG_LOGIN_WAIT: Duration = Duration::from_secs(1);

struct Service {
    accounts: Accounts,
    sessions: Sessions,
    login_tries: LoginTries,
    vpn_file: VpnFile,
    setup: Setup,
}

pub struct Settings {
    pub data_dir: PathBuf,
    /// Folder that systemd writes the last log lines of each stopped unit to.
    pub log_dir: PathBuf,
    /// The server's own address on the internet.
    pub public_ip: Option<Ipv4Addr>,
    pub gluetun_control: SocketAddr,
    pub gluetun_proxy: SocketAddr,
    pub jackui: SocketAddr,
}

/// Builds the service. If the WireGuard file exists, it also tests the VPN and starts the apps.
///
/// # Panics
///
/// Panics outside of a Tokio runtime.
pub fn app(settings: Settings, system: impl System) -> Router {
    let data_dir = settings.data_dir.clone();
    let service = Service {
        setup: Setup::new(settings, system),
        sessions: Sessions::new(&data_dir),
        login_tries: LoginTries::default(),
        vpn_file: VpnFile::new(&data_dir),
        accounts: Accounts::new(data_dir),
    };

    let api = Router::new()
        .route("/links/check", post(check_link))
        .route("/accounts", post(create_account))
        .route("/login", post(log_in))
        .route("/logout", post(log_out))
        .route("/me", get(show_account))
        .route("/vpn/file", put(save_vpn_file))
        .route("/vpn/status", get(show_vpn_status))
        .route("/vpn/report", get(show_report))
        .route("/apps/start", post(start_apps))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(map_response(forbid_caching))
        .with_state(Arc::new(service));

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
    State(service): State<Arc<Service>>,
    link: Result<Json<Link>, JsonRejection>,
) -> response::Result<StatusCode> {
    let link = read_body(link)?;
    run_blocking(move || service.accounts.check_link(&link.code)).await?;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NewAccount {
    code: String,
    name: String,
    password: String,
}

async fn create_account(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
    account: Result<Json<NewAccount>, JsonRejection>,
) -> response::Result<(StatusCode, CookieJar)> {
    let NewAccount {
        code,
        name,
        password,
    } = read_body(account)?;
    let old_token = session_token(&cookies);

    let token = run_blocking(move || {
        let account = service.accounts.create(&code, &name, &password)?;
        Ok(service.sessions.start(&account, old_token.as_deref())?)
    })
    .await?;

    Ok((StatusCode::CREATED, cookies.add(session_cookie(token))))
}

#[derive(Deserialize)]
struct Login {
    name: String,
    password: String,
}

async fn log_in(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    cookies: CookieJar,
    login: Result<Json<Login>, JsonRejection>,
) -> response::Result<(StatusCode, CookieJar)> {
    let login = read_body(login)?;
    let old_token = session_token(&cookies);
    let login_try = service
        .login_tries
        .start(caller_address(&headers))
        .map_err(too_many_tries)?;

    let token = run_blocking(move || {
        let account = service.accounts.log_in(&login.name, &login.password);
        // only counts wrong logins
        if !matches!(account, Ok(None)) {
            service.login_tries.take_back(login_try);
        }

        let Some(account) = account? else {
            return Ok(None);
        };
        let token = service.sessions.start(&account, old_token.as_deref())?;
        Ok(Some(token))
    })
    .await?;

    let Some(token) = token else {
        sleep(WRONG_LOGIN_WAIT).await;
        return Err(StatusCode::UNAUTHORIZED.into());
    };

    Ok((StatusCode::NO_CONTENT, cookies.add(session_cookie(token))))
}

fn too_many_tries(wait: Duration) -> impl IntoResponse {
    let seconds = wait.as_nanos().div_ceil(Duration::from_secs(1).as_nanos());

    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, seconds.to_string())],
    )
}

async fn log_out(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
) -> response::Result<(StatusCode, CookieJar)> {
    if let Some(token) = session_token(&cookies) {
        run_blocking(move || Ok(service.sessions.end(&token)?)).await?;
    }

    // changes nothing if the request had no cookie, because other websites could otherwise log
    // people out
    let cookies = cookies.remove(session_cookie(String::new()));
    Ok((StatusCode::NO_CONTENT, cookies))
}

async fn show_account(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
) -> response::Result<(CookieJar, Json<Profile>)> {
    let (cookies, profile) = visit(&service, cookies).await?;

    Ok((cookies, Json(profile)))
}

#[derive(Deserialize)]
struct FileQuery {
    name: Option<String>,
}

async fn save_vpn_file(
    State(service): State<Arc<Service>>,
    query: Result<Query<FileQuery>, QueryRejection>,
    cookies: CookieJar,
    request: Request,
) -> response::Result<(StatusCode, CookieJar)> {
    let cookies = visit_as_admin(&service, cookies).await?;
    // reads the file after the check because anyone could otherwise fill the memory
    let content = Bytes::from_request(request, &())
        .await
        .map_err(|rejection| (rejection.status(), cookies.clone()))?;
    // checks again because the session can end while the browser sends the file
    let cookies = visit_as_admin(&service, cookies).await?;

    let missing = missing_keys(&content);
    if !missing.is_empty() {
        let answer = Json(json!({ "missing": missing }));
        return Err((StatusCode::UNPROCESSABLE_ENTITY, cookies, answer).into());
    }

    // saves the file without a name if the query is broken
    let name = query.ok().and_then(|Query(query)| query.name);
    run_blocking(move || {
        // starts the run in this closure too because the closure still ends if the browser closes
        // the connection
        let save = || service.vpn_file.save(&content, name);
        Ok(service.setup.replace_file(save)?)
    })
    .await?;

    Ok((StatusCode::NO_CONTENT, cookies))
}

#[derive(Serialize)]
struct VpnAnswer {
    #[serde(flatten)]
    status: SetupStatus,
    file_name: Option<String>,
}

async fn show_vpn_status(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
) -> response::Result<(CookieJar, Json<VpnAnswer>)> {
    let cookies = visit_as_admin(&service, cookies).await?;

    let answer = run_blocking(move || {
        Ok(service.setup.status().map(|status| VpnAnswer {
            status,
            file_name: service.vpn_file.uploaded_name(),
        }))
    })
    .await?;

    match answer {
        Some(answer) => Ok((cookies, Json(answer))),
        None => Err((StatusCode::NOT_FOUND, cookies).into()),
    }
}

async fn show_report(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
) -> response::Result<(CookieJar, String)> {
    let cookies = visit_as_admin(&service, cookies).await?;

    match service.setup.report() {
        Some(report) => Ok((cookies, report)),
        None => Err((StatusCode::NOT_FOUND, cookies).into()),
    }
}

async fn start_apps(
    State(service): State<Arc<Service>>,
    cookies: CookieJar,
) -> response::Result<(StatusCode, CookieJar)> {
    let cookies = visit_as_admin(&service, cookies).await?;

    if service.setup.start_again() {
        Ok((StatusCode::NO_CONTENT, cookies))
    } else {
        Err((StatusCode::NOT_FOUND, cookies).into())
    }
}

/// Finds the account of the session and moves the session's end.
async fn visit(
    service: &Arc<Service>,
    cookies: CookieJar,
) -> response::Result<(CookieJar, Profile)> {
    let service = Arc::clone(service);
    let token = session_token(&cookies).ok_or(StatusCode::UNAUTHORIZED)?;

    let (profile, moved_token) = run_blocking(move || {
        let Some(visit) = service.sessions.visit(&token)? else {
            return Ok(None);
        };
        let Some(profile) = service.accounts.find(&visit.account)? else {
            service.sessions.end(&token)?;
            return Ok(None);
        };
        Ok(Some((profile, visit.moved.then_some(token))))
    })
    .await?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    // sends the cookie again because its `Max-Age` has to move with the end of the session
    let cookies = match moved_token {
        Some(token) => cookies.add(session_cookie(token)),
        None => cookies,
    };
    Ok((cookies, profile))
}

async fn visit_as_admin(service: &Arc<Service>, cookies: CookieJar) -> response::Result<CookieJar> {
    let (cookies, profile) = visit(service, cookies).await?;

    if profile.admin {
        Ok(cookies)
    } else {
        Err((StatusCode::FORBIDDEN, cookies).into())
    }
}

fn session_token(cookies: &CookieJar) -> Option<String> {
    cookies
        .get(SESSION_COOKIE)
        .map(|cookie| cookie.value().to_owned())
}

fn session_cookie(token: String) -> Cookie<'static> {
    let max_age = SESSION_LENGTH
        .try_into()
        .expect("30 days fit into a cookie's duration");

    Cookie::build((SESSION_COOKIE, token))
        .secure(true)
        .http_only(true)
        .same_site(SameSite::Strict)
        .path("/")
        .max_age(max_age)
        .build()
}

fn read_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, StatusCode> {
    // drops the text of the rejection because it can repeat the code or password
    body.map(|Json(value)| value)
        .map_err(|rejection| rejection.status())
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    spawn_blocking(work).await.map_err(io::Error::from)?
}

pub(crate) enum ApiError {
    InvalidLink,
    WrongInput { name: bool, password: bool },
    NameTaken,
    Internal(io::Error),
}

impl From<io::Error> for ApiError {
    fn from(error: io::Error) -> Self {
        Self::Internal(error)
    }
}

impl IntoResponse for ApiError {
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
                eprintln!("internal error: {error}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}
