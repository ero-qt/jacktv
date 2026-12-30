use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{
    select,
    sync::watch,
    time::{sleep, timeout},
};

use super::{
    GLUETUN_FILE, VPN_FILE,
    gluetun::{ControlServer, TunnelStatus, is_proxy_error, read_whoami, request_whoami},
    read_server,
    vpn_status::{Action, Failure, VpnStatus},
};
use crate::{Settings, System, private_file};

const VPN_UNIT: &str = "jacktv-vpn.service";

const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const KILL_SWITCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Time that the VPN has to work again after the tunnel starts.
const RETURN_LIMIT: Duration = Duration::from_secs(60);
const RETURN_CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    /// Number of the latest run, 0 before the first run.
    run: u64,
    status: Option<VpnStatus>,
}

/// Connects the VPN in the background and tests that it hides the server.
pub(crate) struct VpnTest {
    state: Arc<Mutex<State>>,
    latest_run: watch::Sender<u64>,
}

impl VpnTest {
    /// Starts the first run if the WireGuard file exists.
    pub(crate) fn new(settings: Settings, system: impl System) -> Self {
        // also starts if the folder is unreadable because the run then fails with a reason
        let file_exists = settings
            .data_dir
            .join(VPN_FILE)
            .try_exists()
            .unwrap_or(true);

        let state = Arc::default();
        let (latest_run, runs) = watch::channel(0);
        let worker = Worker {
            settings,
            system,
            state: Arc::clone(&state),
        };
        tokio::spawn(worker.work(runs));

        let test = Self { state, latest_run };
        if file_exists {
            test.start();
        }
        test
    }

    /// Starts a new run, which replaces the current run.
    pub(crate) fn start(&self) {
        let mut state = lock(&self.state);
        state.run += 1;
        state.status = Some(VpnStatus::new());

        // sends while `state` is locked because 2 calls at once could otherwise send the older
        // number last
        self.latest_run.send_replace(state.run);
    }

    /// Returns `None` before the first run.
    pub(crate) fn status(&self) -> Option<VpnStatus> {
        let mut status = lock(&self.state).status.clone()?;
        status.measure_step();
        Some(status)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Worker<S> {
    settings: Settings,
    system: S,
    state: Arc<Mutex<State>>,
}

impl<S: System> Worker<S> {
    async fn work(self, mut runs: watch::Receiver<u64>) {
        while runs.changed().await.is_ok() {
            loop {
                let run = *runs.borrow_and_update();

                select! {
                    biased;
                    // drops the current run
                    Ok(()) = runs.changed() => {}
                    () = self.finish(run) => break,
                }
            }
        }
    }

    async fn finish(&self, run: u64) {
        match self.test(run).await {
            Ok(()) => self.update(run, VpnStatus::finish_step),
            Err(failure) => {
                self.update(run, VpnStatus::fail_step);
                self.systemctl("stop").await;
                self.update(run, |status| status.fail(failure));
            }
        }
    }

    async fn test(&self, run: u64) -> Result<(), Failure> {
        self.remove_gluetun_file().map_err(internal)?;

        let public_ip = self.settings.public_ip.ok_or(Failure::NoPublicIp)?;
        self.update(run, |status| status.public_ip = Some(public_ip));
        let proxy = self.settings.gluetun_proxy;
        let control = ControlServer::new(self.settings.gluetun_control, &self.settings.data_dir)
            .map_err(internal)?;

        self.write_gluetun_file(run).await?;
        // stops and starts the unit because `restart` fails while the pod ends with its last
        // container
        self.set_action(run, Action::StopUnit);
        if !self.systemctl("stop").await {
            return Err(Failure::NoConnection);
        }
        self.set_action(run, Action::StartUnit);
        if !self.systemctl("start").await
            || wait_for_answer(control.read_status()).await? != TunnelStatus::Running
        {
            return Err(Failure::NoConnection);
        }

        self.update(run, |status| {
            status.finish_step();
            status.set_action(Action::RequestThroughVpn);
        });
        let address = wait_for_answer(read_whoami(proxy, public_ip)).await?;
        check_address(address, public_ip)?;

        self.update(run, |status| {
            status.vpn_address = Some(address);
            status.finish_step();
            status.set_action(Action::StopTunnel);
        });
        wait_for_answer(control.set_status(TunnelStatus::Stopped)).await?;
        self.set_action(run, Action::RequestWithoutTunnel);
        // accepts no response or the proxy's own error because every other response got through
        // without the tunnel
        if let Ok(Ok(response)) =
            timeout(KILL_SWITCH_TIMEOUT, request_whoami(proxy, public_ip)).await
            && timeout(KILL_SWITCH_TIMEOUT, is_proxy_error(response)).await != Ok(true)
        {
            return Err(Failure::KillSwitchFailed);
        }

        self.set_action(run, Action::StartTunnel);
        let address = timeout(RETURN_LIMIT, async {
            control.set_status(TunnelStatus::Running).await?;
            self.set_action(run, Action::RequestThroughVpn);
            // repeats the request because Gluetun already returns `running` before the tunnel works
            loop {
                if let Ok(address) = wait_for_answer(read_whoami(proxy, public_ip)).await {
                    return io::Result::Ok(address);
                }
                sleep(RETURN_CHECK_INTERVAL).await;
            }
        })
        .await;
        let Ok(Ok(address)) = address else {
            return Err(Failure::NoConnection);
        };
        check_address(address, public_ip)
    }

    /// Removes the copy of an older WireGuard file because Gluetun would use it if this run fails
    /// before it writes a new copy.
    fn remove_gluetun_file(&self) -> io::Result<()> {
        match fs::remove_file(self.settings.data_dir.join(GLUETUN_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Copies the WireGuard file and replaces a server name with its address because Gluetun only
    /// accepts addresses.
    async fn write_gluetun_file(&self, run: u64) -> Result<(), Failure> {
        let data_dir = &self.settings.data_dir;
        let mut content = fs::read(data_dir.join(VPN_FILE)).map_err(internal)?;

        if let Some((server, port)) = read_server(&content) {
            self.update(run, |status| status.server = Some(server.clone()));

            if server.parse::<IpAddr>().is_err() {
                self.set_action(run, Action::LookUpServer);
                let addresses = self.system.find_addresses(&server).await;
                let address = addresses
                    .unwrap_or_default()
                    .into_iter()
                    .find(IpAddr::is_ipv4)
                    .ok_or(Failure::ServerNotFound)?;

                // Gluetun merges both `[Peer]` sections and uses the last value
                content.extend(format!("\n[Peer]\nEndpoint = {address}{port}\n").into_bytes());
            }
        }

        // writes on this thread because a write on another thread could end after a newer run's
        private_file::save_bytes(&data_dir.join(GLUETUN_FILE), &content).map_err(internal)
    }

    async fn systemctl(&self, verb: &'static str) -> bool {
        self.system
            .systemctl(verb, VPN_UNIT)
            .await
            .unwrap_or_else(|error| {
                eprintln!("can't run systemctl: {error}");
                false
            })
    }

    fn set_action(&self, run: u64, action: Action) {
        self.update(run, |status| status.set_action(action));
    }

    /// Changes the status unless a newer run has started.
    fn update(&self, run: u64, change: impl FnOnce(&mut VpnStatus)) {
        let mut state = lock(&self.state);

        if state.run == run
            && let Some(status) = &mut state.status
        {
            change(status);
        }
    }
}

async fn wait_for_answer<T>(answer: impl Future<Output = io::Result<T>>) -> Result<T, Failure> {
    match timeout(ANSWER_TIMEOUT, answer).await {
        Ok(Ok(answer)) => Ok(answer),
        _ => Err(Failure::NoConnection),
    }
}

fn check_address(address: Ipv4Addr, public_ip: Ipv4Addr) -> Result<(), Failure> {
    // private range of internet providers and VPNs like Tailscale (RFC 6598)
    let is_shared = matches!(address.octets(), [100, 64..=127, ..]);

    if address == public_ip
        || address.is_private()
        || is_shared
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
    {
        Err(Failure::AddressNotHidden)
    } else {
        Ok(())
    }
}

fn internal(error: io::Error) -> Failure {
    eprintln!("internal error: {error}");
    Failure::Internal
}

#[cfg(test)]
mod tests {
    mod address;
}
