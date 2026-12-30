use std::{
    fs, io,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};

use axum::http::{HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Limited};
use hyper::{
    body::{Bytes, Incoming},
    client::conn::http1,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;

const ENV_FILE: &str = "vpn.env";
const KEY_VARIABLE: &str = "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE";
const STATUS_BODY_LIMIT: usize = 1024;
/// Body of the proxy's response with status 500 when its own request fails.
const PROXY_ERROR: &[u8] = b"server error\n";

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TunnelStatus {
    Running,
    Stopped,
}

#[derive(Deserialize, Serialize)]
struct Tunnel {
    status: TunnelStatus,
}

pub(super) struct ControlServer {
    address: SocketAddr,
    key: HeaderValue,
}

impl ControlServer {
    /// Reads the control server's key from the file that the VPN's container uses.
    pub(super) fn new(address: SocketAddr, data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join(ENV_FILE);
        let key = read_key(&fs::read_to_string(&path)?).ok_or_else(|| {
            io::Error::other(format!("no API key for Gluetun in '{}'", path.display()))
        })?;

        Ok(Self { address, key })
    }

    pub(super) async fn read_status(&self) -> io::Result<TunnelStatus> {
        let response = self.send(Method::GET, String::new()).await?;
        let body = read_body(response, STATUS_BODY_LIMIT).await?;
        let tunnel: Tunnel = serde_json::from_slice(&body)?;

        Ok(tunnel.status)
    }

    pub(super) async fn set_status(&self, status: TunnelStatus) -> io::Result<()> {
        let body = serde_json::to_string(&Tunnel { status })?;
        let response = self.send(Method::PUT, body).await?;

        read_body(response, STATUS_BODY_LIMIT).await.map(drop)
    }

    async fn send(&self, method: Method, body: String) -> io::Result<Response<Incoming>> {
        let request = Request::builder()
            .method(method)
            .uri("/v1/vpn/status")
            .header(header::HOST, self.address.to_string())
            .header("X-API-Key", &self.key)
            .body(body)
            .map_err(io::Error::other)?;

        send(self.address, request).await
    }
}

/// Sends a request through the VPN to `/whoami` at the server's own public address, which returns
/// the address the request came from.
pub(super) async fn request_whoami(
    proxy: SocketAddr,
    public_ip: Ipv4Addr,
) -> io::Result<Response<Incoming>> {
    let request = Request::get(format!("http://{public_ip}/whoami"))
        .header(header::HOST, public_ip.to_string())
        .body(String::new())
        .map_err(io::Error::other)?;

    send(proxy, request).await
}

pub(super) async fn read_whoami(proxy: SocketAddr, public_ip: Ipv4Addr) -> io::Result<Ipv4Addr> {
    let response = request_whoami(proxy, public_ip).await?;
    let body = read_body(response, "255.255.255.255".len()).await?;

    str::from_utf8(&body)
        .map_err(io::Error::other)?
        .parse()
        .map_err(io::Error::other)
}

/// Returns whether the response comes from the proxy itself instead of the server behind it.
pub(super) async fn is_proxy_error(response: Response<Incoming>) -> bool {
    response.status() == StatusCode::INTERNAL_SERVER_ERROR
        && collect_body(response, PROXY_ERROR.len())
            .await
            .is_ok_and(|body| body == PROXY_ERROR)
}

async fn send(address: SocketAddr, request: Request<String>) -> io::Result<Response<Incoming>> {
    let connection = TokioIo::new(TcpStream::connect(address).await?);
    let (mut sender, connection) = http1::handshake(connection)
        .await
        .map_err(io::Error::other)?;
    // ends when `sender` and the response are dropped
    tokio::spawn(connection);

    sender.send_request(request).await.map_err(io::Error::other)
}

/// Reads the body of a response and returns an error if the status isn't 200.
async fn read_body(response: Response<Incoming>, limit: usize) -> io::Result<Bytes> {
    if response.status() != StatusCode::OK {
        return Err(io::Error::other(response.status().to_string()));
    }

    collect_body(response, limit).await
}

async fn collect_body(response: Response<Incoming>, limit: usize) -> io::Result<Bytes> {
    let body = Limited::new(response.into_body(), limit)
        .collect()
        .await
        .map_err(io::Error::other)?;
    Ok(body.to_bytes())
}

fn read_key(env: &str) -> Option<HeaderValue> {
    #[derive(Deserialize)]
    struct Role {
        apikey: String,
    }

    let role = env
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(KEY_VARIABLE)?.strip_prefix('='))?;
    let role: Role = serde_json::from_str(role).ok()?;

    HeaderValue::try_from(role.apikey).ok()
}

#[cfg(test)]
mod tests {
    mod api_key;
}
