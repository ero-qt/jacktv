use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use tokio::time::{Instant, timeout};

use super::{
    GLUETUN_FILE, VPN_FILE,
    gluetun::{ControlServer, TunnelStatus, is_proxy_error, read_whoami, request_whoami},
    read_server,
    vpn_status::{Action, Failure, VpnStatus},
};
use crate::{
    System,
    cause::{Cause, FileOperation},
    http::{RequestError, repeat_until_answer, wait_for_answer},
    private_file,
    setup::Worker,
};

pub(crate) const VPN_UNIT: &str = "jacktv-vpn.service";
const VPN_DEPENDENCIES: [&str; 2] = ["jacktv-network.service", "jacktv-pod.service"];

const KILL_SWITCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Time that the VPN has to work again after the tunnel starts.
const RETURN_LIMIT: Duration = Duration::from_secs(60);

impl<S: System> Worker<S> {
    /// Connects the VPN and tests that it hides the server.
    pub(crate) async fn test_vpn(&self, run: u64) -> Result<(), Failure> {
        self.remove_gluetun_file()
            .map_err(|error| internal(Cause::file(FileOperation::Remove, GLUETUN_FILE, &error)))?;

        let public_ip = self.settings.public_ip.ok_or(Failure::NoPublicIp)?;
        self.update(run, |status| status.public_ip = Some(public_ip));
        let proxy = self.settings.gluetun_proxy;
        let control = ControlServer::new(self.settings.gluetun_control, &self.settings.data_dir)
            .map_err(internal)?;

        self.write_gluetun_file(run).await?;
        // stops and starts the unit because `restart` fails while the pod ends with its last
        // container
        self.set_action(run, Action::StopUnit);
        self.stop_unit(VPN_UNIT).await.map_err(no_connection)?;
        self.set_action(run, Action::StartUnit);
        self.note_start(run, VPN_UNIT);
        let start = self.system.systemctl("start", VPN_UNIT).await;
        self.check_start(start, VPN_UNIT, &VPN_DEPENDENCIES)
            .await
            .map_err(no_connection)?;
        let status = self.wait_for_vpn(control.read_status()).await?;
        if status != TunnelStatus::Running {
            return Err(no_connection(Cause::TunnelStatus { status }));
        }

        self.update(run, |status| {
            status.finish_step();
            status.set_action(Action::RequestThroughVpn);
        });
        let address = self.wait_for_vpn(read_whoami(proxy, public_ip)).await?;
        check_address(address, public_ip)?;

        self.update(run, |status| {
            status.vpn_address = Some(address);
            status.finish_step();
            status.set_action(Action::StopTunnel);
        });
        self.wait_for_vpn(control.set_status(TunnelStatus::Stopped))
            .await?;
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
        let address = self
            .start_tunnel(run, &control, public_ip)
            .await
            .map_err(no_connection)?;
        check_address(address, public_ip)?;

        self.update(run, VpnStatus::finish_step);
        Ok(())
    }

    /// Starts the tunnel and waits until the VPN works again.
    async fn start_tunnel(
        &self,
        run: u64,
        control: &ControlServer,
        public_ip: Ipv4Addr,
    ) -> Result<Ipv4Addr, Cause> {
        let start = Instant::now();
        let error = match timeout(RETURN_LIMIT, control.set_status(TunnelStatus::Running)).await {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.into_cause(None)),
            Err(_) => Some(Cause::NoAnswer {
                seconds: RETURN_LIMIT.as_secs(),
            }),
        };
        if let Some(cause) = error {
            return Err(self.check_units(cause, &[VPN_UNIT]).await);
        }

        self.set_action(run, Action::RequestThroughVpn);
        // repeats the request because Gluetun already returns `running` before the tunnel works
        let address = repeat_until_answer(start, RETURN_LIMIT, || {
            read_whoami(self.settings.gluetun_proxy, public_ip)
        })
        .await;
        match address {
            Ok(address) => Ok(address),
            Err(cause) => Err(self.check_units(cause, &[VPN_UNIT]).await),
        }
    }

    pub(super) async fn wait_for_vpn<T>(
        &self,
        answer: impl Future<Output = Result<T, RequestError>>,
    ) -> Result<T, Failure> {
        match wait_for_answer(answer).await {
            Ok(answer) => Ok(answer),
            Err(cause) => Err(no_connection(self.check_units(cause, &[VPN_UNIT]).await)),
        }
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
        let mut content = fs::read(data_dir.join(VPN_FILE))
            .map_err(|error| internal(Cause::file(FileOperation::Read, VPN_FILE, &error)))?;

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
        private_file::save_bytes(&data_dir.join(GLUETUN_FILE), &content)
            .map_err(|error| internal(Cause::file(FileOperation::Write, GLUETUN_FILE, &error)))
    }
}

pub(super) fn check_address(address: Ipv4Addr, public_ip: Ipv4Addr) -> Result<(), Failure> {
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

fn no_connection(cause: Cause) -> Failure {
    Failure::NoConnection { cause }
}

fn internal(cause: Cause) -> Failure {
    eprintln!("internal error: {cause:?}");
    Failure::Internal { cause }
}

#[cfg(test)]
mod tests {
    mod address;
}
