use std::{
    collections::HashSet,
    fs, io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{ExitStatus, Output},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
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
    time::{Instant, sleep},
};

pub(super) const CONTROL_KEY: &str = "control-key";
pub(super) const PUBLIC_IP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
pub(super) const VPN_ADDRESS: &str = "198.51.100.7";
pub(super) const JACKUI_UNIT: &str = "jacktv-jackui.service";
/// Body of the proxy's response with status 500 when its own request fails.
pub(super) const PROXY_ERROR: &str = "server error\n";

/// Results of the fake system's parts. The VPN test passes and the apps start with the default.
pub(super) struct Behavior {
    pub(super) stop: fn() -> io::Result<bool>,
    pub(super) start: fn() -> io::Result<bool>,
    /// Returns whether an app starts, from its unit and the number of the attempt.
    pub(super) start_app: fn(&str, usize) -> io::Result<bool>,
    /// Error output of a failed `systemctl`.
    pub(super) stderr: &'static str,
    /// Returns the properties of a unit. `None` returns those of a unit that runs, or exits with
    /// code 1 if its start fails.
    pub(super) show_unit: fn(&str) -> Option<&'static str>,
    /// Returns the log that systemd writes when a unit stops or doesn't start.
    pub(super) log: fn(&str) -> Option<String>,
    /// Returns JackUI's response from the time since its start. JackUI doesn't respond for `None`.
    pub(super) health: fn(Duration) -> Option<String>,
    /// Returns the output of `podman --version`.
    pub(super) podman: fn() -> io::Result<String>,
    pub(super) lookup: fn() -> io::Result<Vec<IpAddr>>,
    /// Status and body that the control server returns for `GET /v1/vpn/status`.
    pub(super) vpn_status: (u16, &'static str),
    /// Statuses that the control server returns for `PUT /v1/vpn/status`.
    pub(super) tunnel_stop: u16,
    pub(super) tunnel_start: u16,
    /// Time that each lookup, `systemctl` call, tunnel change and response of the proxy and JackUI
    /// takes.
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
            start_app: |_, _| Ok(true),
            stderr: "Job for the unit failed because the control process exited with error code.\n",
            show_unit: |_| None,
            log: |_| None,
            health: |_| Some(ok("")),
            podman: || Ok("podman version 5.4.2\n".to_owned()),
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

/// Imitates the units, Gluetun's control server, Gluetun's proxy and JackUI.
#[derive(Clone)]
pub(super) struct FakeSystem {
    control: SocketAddr,
    proxy: SocketAddr,
    jackui: SocketAddr,
    behavior: Arc<Behavior>,
    /// A start of the VPN's unit waits for 1 permit.
    pub(super) starts: Arc<Semaphore>,
    /// A start of an app's unit waits for 1 permit.
    pub(super) app_starts: Arc<Semaphore>,
    calls: Arc<Mutex<Vec<String>>>,
    tunnel: Arc<Mutex<Tunnel>>,
    /// Replaces the proxy's responses while the tunnel runs.
    tunnel_answer: Arc<Mutex<Option<Option<String>>>>,
    jackui_start: Arc<Mutex<Option<Instant>>>,
    failed_units: Arc<Mutex<HashSet<&'static str>>>,
    hides_units: Arc<AtomicBool>,
    log_dir: Arc<Mutex<PathBuf>>,
}

impl FakeSystem {
    pub(super) async fn start(behavior: Behavior) -> Self {
        let control_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let proxy_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let jackui_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();

        let system = Self {
            control: control_listener.local_addr().unwrap(),
            proxy: proxy_listener.local_addr().unwrap(),
            jackui: jackui_listener.local_addr().unwrap(),
            behavior: Arc::new(behavior),
            starts: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
            app_starts: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
            calls: Arc::default(),
            tunnel: Arc::new(Mutex::new(Tunnel::Fresh)),
            tunnel_answer: Arc::default(),
            jackui_start: Arc::default(),
            failed_units: Arc::default(),
            hides_units: Arc::default(),
            log_dir: Arc::default(),
        };

        let control = Router::new()
            .route("/v1/vpn/status", get(read_status).put(change_status))
            .with_state(system.clone());
        tokio::spawn(async move { axum::serve(control_listener, control).await });
        tokio::spawn(system.clone().serve(proxy_listener, Self::proxy_response));
        tokio::spawn(system.clone().serve(jackui_listener, Self::health_response));

        system
    }

    pub(super) fn settings(&self, data_dir: &Path) -> Settings {
        let log_dir = data_dir.join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        self.log_dir.lock().unwrap().clone_from(&log_dir);

        Settings {
            data_dir: data_dir.to_path_buf(),
            log_dir,
            public_ip: Some(PUBLIC_IP),
            gluetun_control: self.control,
            gluetun_proxy: self.proxy,
            jackui: self.jackui,
        }
    }

    /// Lets starts of the VPN's unit wait until `starts` gets permits.
    pub(super) fn hold_starts(&self) {
        self.starts.forget_permits(Semaphore::MAX_PERMITS);
    }

    /// Lets starts of the apps' units wait until `app_starts` gets permits.
    pub(super) fn hold_app_starts(&self) {
        self.app_starts.forget_permits(Semaphore::MAX_PERMITS);
    }

    /// Changes the proxy's responses while the tunnel runs. The proxy doesn't respond for `None`.
    pub(super) fn change_tunnel_answer(&self, answer: Option<String>) {
        *self.tunnel_answer.lock().unwrap() = Some(answer);
    }

    /// Lets a unit that runs exit with code 1.
    pub(super) fn end_unit(&self, unit: &'static str) {
        self.failed_units.lock().unwrap().insert(unit);
        self.write_log(unit);
    }

    /// Sets whether `systemctl show` fails.
    pub(super) fn hide_units(&self, hides_units: bool) {
        self.hides_units.store(hides_units, Ordering::Relaxed);
    }

    /// All calls of the units, the control server, the proxy, JackUI and the lookup in their order.
    pub(super) fn calls(&self) -> MutexGuard<'_, Vec<String>> {
        self.calls.lock().unwrap()
    }

    async fn serve(self, listener: TcpListener, respond: fn(&Self) -> Option<String>) {
        while let Ok((connection, _)) = listener.accept().await {
            tokio::spawn(self.clone().answer_request(connection, respond));
        }
    }

    async fn answer_request(self, connection: TcpStream, respond: fn(&Self) -> Option<String>) {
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

        let answer = respond(&self);
        sleep(self.behavior.delay).await;
        match answer {
            // ignores a failure because the client may stop reading
            Some(answer) => drop(connection.write_all(answer.as_bytes()).await),
            None => std::future::pending().await,
        }
    }

    fn proxy_response(&self) -> Option<String> {
        let tunnel = *self.tunnel.lock().unwrap();
        if tunnel != Tunnel::Stopped
            && let Some(answer) = self.tunnel_answer.lock().unwrap().clone()
        {
            return answer;
        }

        let answer = match tunnel {
            Tunnel::Fresh => &self.behavior.before_stop,
            Tunnel::Stopped => &self.behavior.without_tunnel,
            Tunnel::StartedAgain => &self.behavior.after_restart,
        };

        answer.clone()
    }

    fn health_response(&self) -> Option<String> {
        let start = self.jackui_start.lock().unwrap();

        (self.behavior.health)(start.expect("JackUI should run").elapsed())
    }
}

async fn read_status(
    State(system): State<FakeSystem>,
    headers: HeaderMap,
) -> (StatusCode, &'static str) {
    if !has_key(&headers) {
        return (StatusCode::UNAUTHORIZED, "");
    }

    let (status, body) = system.behavior.vpn_status;
    (StatusCode::from_u16(status).unwrap(), body)
}

async fn change_status(
    State(system): State<FakeSystem>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, &'static str) {
    if !has_key(&headers) {
        return (StatusCode::UNAUTHORIZED, "");
    }

    let (tunnel, status) = match body.as_str() {
        r#"{"status":"stopped"}"# => (Tunnel::Stopped, system.behavior.tunnel_stop),
        r#"{"status":"running"}"# => (Tunnel::StartedAgain, system.behavior.tunnel_start),
        _ => return (StatusCode::BAD_REQUEST, ""),
    };
    *system.tunnel.lock().unwrap() = tunnel;
    system.calls().push(format!("PUT {body}"));
    sleep(system.behavior.delay).await;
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

impl FakeSystem {
    fn write_log(&self, unit: &str) {
        if let Some(log) = (self.behavior.log)(unit) {
            let file = unit.replace(".service", ".log");
            // the clock of the file system can be some milliseconds late
            std::thread::sleep(Duration::from_millis(20));
            fs::write(self.log_dir.lock().unwrap().join(file), log).unwrap();
        }
    }

    fn end_start(&self, unit: &'static str, result: io::Result<bool>) -> io::Result<Output> {
        let mut failed_units = self.failed_units.lock().unwrap();
        if matches!(result, Ok(true)) {
            failed_units.remove(unit);
        } else {
            failed_units.insert(unit);
            self.write_log(unit);
        }

        self.end_command(result)
    }

    fn end_command(&self, result: io::Result<bool>) -> io::Result<Output> {
        let succeeded = result?;

        Ok(Output {
            // the exit code is in the second byte
            status: ExitStatus::from_raw(if succeeded { 0 } else { 1 << 8 }),
            stdout: Vec::new(),
            stderr: if succeeded { "" } else { self.behavior.stderr }.into(),
        })
    }
}

impl System for FakeSystem {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<Output> {
        self.calls().push(format!("{verb} {unit}"));
        sleep(self.behavior.delay).await;
        if verb == "stop" {
            self.write_log(unit);
            return self.end_command((self.behavior.stop)());
        }

        self.starts.acquire().await.unwrap().forget();
        *self.tunnel.lock().unwrap() = Tunnel::Fresh;
        self.end_start(unit, (self.behavior.start)())
    }

    async fn start_app(&self, unit: &'static str) -> io::Result<Output> {
        let call = format!("start {unit}");
        self.calls().push(call.clone());
        let attempt = self.calls().iter().filter(|name| **name == call).count();
        sleep(self.behavior.delay).await;

        self.app_starts.acquire().await.unwrap().forget();
        if unit == JACKUI_UNIT {
            *self.jackui_start.lock().unwrap() = Some(Instant::now());
        }
        self.end_start(unit, (self.behavior.start_app)(unit, attempt))
    }

    async fn show_unit(&self, unit: &'static str) -> io::Result<String> {
        if self.hides_units.load(Ordering::Relaxed) {
            return Err(io::Error::other("exit status: 1"));
        }

        let default = if self.failed_units.lock().unwrap().contains(unit) {
            "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=1\n"
        } else {
            "ActiveState=active\nResult=success\nExecMainCode=0\nExecMainStatus=0\n"
        };

        Ok((self.behavior.show_unit)(unit)
            .unwrap_or(default)
            .to_owned())
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        self.calls().push(format!("lookup {host}"));
        sleep(self.behavior.delay).await;
        (self.behavior.lookup)()
    }

    fn read_os_release(&self) -> io::Result<String> {
        Ok("NAME=\"Example\"\nPRETTY_NAME=\"Example Linux 13\"\n".to_owned())
    }

    async fn show_podman_version(&self) -> io::Result<String> {
        (self.behavior.podman)()
    }
}
