use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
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
    time::sleep,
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
    /// Statuses that the control server returns for `PUT /v1/vpn/status`.
    pub(super) tunnel_stop: u16,
    pub(super) tunnel_start: u16,
    /// Time that each lookup, `systemctl` call, tunnel change and response of the proxy takes.
    pub(super) delay: Duration,
    /// Responses of the proxy before the tunnel stops, while it's stopped and after it starts
    /// again. The proxy doesn't respond for `None`.
    pub(super) before_stop: Option<String>,
    pub(super) without_tunnel: Option<String>,
    pub(super) after_restart: Option<String>,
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
            tunnel_stop: 200,
            tunnel_start: 200,
            delay: Duration::ZERO,
            before_stop: Some(ok(VPN_ADDRESS)),
            without_tunnel: Some(response(500, PROXY_ERROR)),
            after_restart: Some(ok(VPN_ADDRESS)),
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
    Stopped,
    StartedAgain,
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
            Tunnel::Fresh => &self.behavior.before_stop,
            Tunnel::Stopped => &self.behavior.without_tunnel,
            Tunnel::StartedAgain => &self.behavior.after_restart,
        };
        sleep(self.behavior.delay).await;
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

    let (tunnel, status) = match body.as_str() {
        r#"{"status":"stopped"}"# => (Tunnel::Stopped, vpn.behavior.tunnel_stop),
        r#"{"status":"running"}"# => (Tunnel::StartedAgain, vpn.behavior.tunnel_start),
        _ => return (StatusCode::BAD_REQUEST, ""),
    };
    *vpn.tunnel.lock().unwrap() = tunnel;
    vpn.calls().push(format!("PUT {body}"));
    sleep(vpn.behavior.delay).await;
    (
        StatusCode::from_u16(status).unwrap(),
        r#"{"outcome":"done"}"#,
    )
}

fn has_key(headers: &HeaderMap) -> bool {
    headers
        .get("X-API-Key")
        .is_some_and(|key| key == CONTROL_KEY)
}

impl System for FakeVpn {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<bool> {
        self.calls().push(format!("{verb} {unit}"));
        sleep(self.behavior.delay).await;
        if verb == "stop" {
            return (self.behavior.stop)();
        }

        self.starts.acquire().await.unwrap().forget();
        *self.tunnel.lock().unwrap() = Tunnel::Fresh;
        (self.behavior.start)()
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        self.calls().push(format!("lookup {host}"));
        sleep(self.behavior.delay).await;
        (self.behavior.lookup)()
    }
}
