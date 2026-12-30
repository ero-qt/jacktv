use std::{io, net::IpAddr};

use tokio::{net::lookup_host, process::Command};

/// The parts of the operating system that the VPN test uses.
pub trait System: Send + Sync + 'static {
    /// Runs `systemctl` and returns whether it succeeded.
    fn systemctl(
        &self,
        verb: &'static str,
        unit: &'static str,
    ) -> impl Future<Output = io::Result<bool>> + Send;

    fn find_addresses(&self, host: &str) -> impl Future<Output = io::Result<Vec<IpAddr>>> + Send;
}

pub struct LocalSystem;

impl System for LocalSystem {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<bool> {
        let status = Command::new("systemctl")
            .args([verb, unit])
            .kill_on_drop(true)
            .status()
            .await?;

        Ok(status.success())
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let addresses = lookup_host((host, 0)).await?;

        Ok(addresses.map(|address| address.ip()).collect())
    }
}
