use std::{io, net::IpAddr};

use tokio::{net::lookup_host, process::Command};

/// The parts of the operating system that the service uses.
pub trait System: Send + Sync + 'static {
    /// Runs `systemctl` and returns whether it succeeded.
    fn systemctl(
        &self,
        verb: &'static str,
        unit: &'static str,
    ) -> impl Future<Output = io::Result<bool>> + Send;

    /// Starts the unit of an app and returns whether it succeeded. Fails if the VPN's unit is off.
    fn start_app(&self, unit: &'static str) -> impl Future<Output = io::Result<bool>> + Send;

    fn find_addresses(&self, host: &str) -> impl Future<Output = io::Result<Vec<IpAddr>>> + Send;
}

pub struct LocalSystem;

impl System for LocalSystem {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<bool> {
        run_systemctl(&[verb, unit]).await
    }

    async fn start_app(&self, unit: &'static str) -> io::Result<bool> {
        // ignores requirements because systemd would otherwise start the VPN again without its test
        run_systemctl(&["start", "--job-mode=ignore-requirements", unit]).await
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let addresses = lookup_host((host, 0)).await?;

        Ok(addresses.map(|address| address.ip()).collect())
    }
}

async fn run_systemctl(arguments: &[&str]) -> io::Result<bool> {
    let status = Command::new("systemctl")
        .args(arguments)
        .kill_on_drop(true)
        .status()
        .await?;

    Ok(status.success())
}
