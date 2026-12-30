use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use tokio::time::{sleep, timeout};

use super::{
    GLUETUN_FILE, VPN_FILE,
    gluetun::{ControlServer, TunnelStatus, is_proxy_error, read_whoami, request_whoami},
    read_server,
    vpn_status::{Action, Failure, VpnStatus},
};
use crate::{System, http::ANSWER_TIMEOUT, private_file, setup::Worker};

pub(crate) const VPN_UNIT: &str = "jacktv-vpn.service";

const KILL_SWITCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Time that the VPN has to work again after the tunnel starts.
const RETURN_LIMIT: Duration = Duration::from_secs(60);
const RETURN_CHECK_INTERVAL: Duration = Duration::from_secs(1);

impl<S: System> Worker<S> {
    /// Connects the VPN and tests that it hides the server.
    pub(crate) async fn test_vpn(&self, run: u64) -> Result<(), Failure> {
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
        if !self.systemctl("stop", VPN_UNIT).await {
            return Err(Failure::NoConnection);
        }
        self.set_action(run, Action::StartUnit);
        if !self.systemctl("start", VPN_UNIT).await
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
        check_address(address, public_ip)?;

        self.update(run, VpnStatus::finish_step);
        Ok(())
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
