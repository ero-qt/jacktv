use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use server::{Settings, System};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

pub(super) const CONTROL_KEY: &str = "control-key";
pub(super) const PUBLIC_IP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
pub(super) const VPN_ADDRESS: &str = "198.51.100.7";
/// Body of the proxy's response with status 500 when its own request fails.
pub(super) const PROXY_ERROR: &str = "server error\n";

/// Results of the fake VPN's parts. The VPN test passes with the default.
pub(super) struct Behavior {
    pub(super) stop: fn() -> io::Result<bool>,
    pub(super) start: fn() -> io::Result<bool>,
    pub(super) lookup: fn() -> io::Result<Vec<IpAddr>>,
    /// Status and body that the control server returns for `GET /v1/vpn/status`.
    pub(super) vpn_status: (u16, &'static str),
    /// Status that the control server returns for `PUT /v1/vpn/status`.
    pub(super) vpn_change: u16,
    /// Responses of the proxy before the cut, during the cut and after it. The proxy doesn't
    /// respond for `None`.
    pub(super) before_cut: Option<String>,
    pub(super) during_cut: Option<String>,
    pub(super) after_cut: Option<String>,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            stop: || Ok(true),
            start: || Ok(true),
            lookup: || {
                Ok(vec![
                    "2001:db8::7".parse().unwrap(),
                    "203.0.113.7".parse().unwrap(),
                ])
            },
            vpn_status: (200, r#"{"status":"running"}"#),
            vpn_change: 200,
            before_cut: Some(ok(VPN_ADDRESS)),
            during_cut: Some(response(500, PROXY_ERROR)),
            after_cut: Some(ok(VPN_ADDRESS)),
        }
    }
}

pub(super) fn ok(body: &str) -> String {
    response(200, body)
}

pub(super) fn response(status: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Tunnel {
    Fresh,
    Cut,
    Restored,
}

/// Imitates the VPN's unit, Gluetun's control server and Gluetun's proxy.
#[derive(Clone)]
pub(super) struct FakeVpn {
    control: SocketAddr,
    proxy: SocketAddr,
    behavior: Arc<Behavior>,
    /// A start of the unit waits for 1 permit.
    pub(super) starts: Arc<Semaphore>,
    calls: Arc<Mutex<Vec<String>>>,
    tunnel: Arc<Mutex<Tunnel>>,
}

impl FakeVpn {
    pub(super) async fn start(behavior: Behavior) -> Self {
        let control_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let proxy_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();

        let vpn = Self {
            control: control_listener.local_addr().unwrap(),
            proxy: proxy_listener.local_addr().unwrap(),
            behavior: Arc::new(behavior),
            starts: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
            calls: Arc::default(),
            tunnel: Arc::new(Mutex::new(Tunnel::Fresh)),
        };

        let control = Router::new()
            .route("/v1/vpn/status", get(read_status).put(change_status))
            .with_state(vpn.clone());
        tokio::spawn(async move { axum::serve(control_listener, control).await });
        tokio::spawn(vpn.clone().serve_proxy(proxy_listener));

        vpn
    }

    pub(super) fn settings(&self, data_dir: &Path) -> Settings {
        Settings {
            data_dir: data_dir.to_path_buf(),
            public_ip: Some(PUBLIC_IP),
            gluetun_control: self.control,
            gluetun_proxy: self.proxy,
        }
    }

    /// Lets starts of the unit wait until `starts` gets permits.
    pub(super) fn hold_starts(&self) {
        self.starts.forget_permits(Semaphore::MAX_PERMITS);
    }

    /// All calls of the unit, the control server, the proxy and the lookup in their order.
    pub(super) fn calls(&self) -> MutexGuard<'_, Vec<String>> {
        self.calls.lock().unwrap()
    }

    async fn serve_proxy(self, listener: TcpListener) {
        while let Ok((connection, _)) = listener.accept().await {
            tokio::spawn(self.clone().answer_proxy_request(connection));
        }
    }

    async fn answer_proxy_request(self, connection: TcpStream) {
        let mut connection = BufReader::new(connection);
        let mut request_line = String::new();
        if connection.read_line(&mut request_line).await.unwrap_or(0) == 0 {
            // the client's time ran out before it sent the request
            return;
        }
        let mut header = String::new();
        while connection.read_line(&mut header).await.unwrap() > 2 {
            header.clear();
        }
        self.calls().push(request_line.trim_end().to_owned());

        let tunnel = *self.tunnel.lock().unwrap();
        let answer = match tunnel {
            Tunnel::Fresh => &self.behavior.before_cut,
            Tunnel::Cut => &self.behavior.during_cut,
            Tunnel::Restored => &self.behavior.after_cut,
        };
        match answer {
            // ignores a failure because the client may stop reading
            Some(answer) => drop(connection.write_all(answer.as_bytes()).await),
            None => std::future::pending().await,
        }
    }
}

async fn read_status(State(vpn): State<FakeVpn>, headers: HeaderMap) -> (StatusCode, &'static str) {
    if !has_key(&headers) {
        return (StatusCode::UNAUTHORIZED, "");
    }

    let (status, body) = vpn.behavior.vpn_status;
    (StatusCode::from_u16(status).unwrap(), body)
}

async fn change_status(
    State(vpn): State<FakeVpn>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, &'static str) {
    if !has_key(&headers) {
        return (StatusCode::UNAUTHORIZED, "");
    }

    *vpn.tunnel.lock().unwrap() = match body.as_str() {
        r#"{"status":"stopped"}"# => Tunnel::Cut,
        r#"{"status":"running"}"# => Tunnel::Restored,
        _ => return (StatusCode::BAD_REQUEST, ""),
    };
    vpn.calls().push(format!("PUT {body}"));
    let status = StatusCode::from_u16(vpn.behavior.vpn_change).unwrap();
    (status, r#"{"outcome":"done"}"#)
}

fn has_key(headers: &HeaderMap) -> bool {
    headers
        .get("X-API-Key")
        .is_some_and(|key| key == CONTROL_KEY)
}

impl System for FakeVpn {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<bool> {
        self.calls().push(format!("{verb} {unit}"));
        if verb == "stop" {
            return (self.behavior.stop)();
        }

        self.starts.acquire().await.unwrap().forget();
        *self.tunnel.lock().unwrap() = Tunnel::Fresh;
        (self.behavior.start)()
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        self.calls().push(format!("lookup {host}"));
        (self.behavior.lookup)()
    }
}
