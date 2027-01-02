mod unit_state;

use std::{
    fs, io,
    net::IpAddr,
    process::{Output, Stdio},
};

use tokio::{net::lookup_host, process::Command};

pub(crate) use unit_state::{UnitState, short_name};

/// Lets an app start without its requirements because systemd would otherwise start the VPN again
/// without its test.
pub(crate) const IGNORE_REQUIREMENTS: &str = "--job-mode=ignore-requirements";

/// The parts of the operating system that the service uses.
pub trait System: Send + Sync + 'static {
    /// Runs `systemctl` with a verb for a unit.
    fn systemctl(
        &self,
        verb: &'static str,
        unit: &'static str,
    ) -> impl Future<Output = io::Result<Output>> + Send;

    /// Starts the unit of an app. Fails if the VPN's unit is off.
    fn start_app(&self, unit: &'static str) -> impl Future<Output = io::Result<Output>> + Send;

    /// Returns the output of `systemctl show` for a unit. Fails if the command fails.
    fn show_unit(&self, unit: &'static str) -> impl Future<Output = io::Result<String>> + Send;

    fn find_addresses(&self, host: &str) -> impl Future<Output = io::Result<Vec<IpAddr>>> + Send;

    /// Returns the content of `/etc/os-release`.
    fn read_os_release(&self) -> io::Result<String>;

    /// Returns the output of `podman --version`.
    fn show_podman_version(&self) -> impl Future<Output = io::Result<String>> + Send;
}

pub struct LocalSystem;

impl System for LocalSystem {
    async fn systemctl(&self, verb: &'static str, unit: &'static str) -> io::Result<Output> {
        run_systemctl(&[verb, unit]).await
    }

    async fn start_app(&self, unit: &'static str) -> io::Result<Output> {
        run_systemctl(&["start", IGNORE_REQUIREMENTS, unit]).await
    }

    async fn show_unit(&self, unit: &'static str) -> io::Result<String> {
        let output = run_systemctl(&["show", unit]).await?;
        if !output.status.success() {
            return Err(io::Error::other(output.status.to_string()));
        }

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    async fn find_addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let addresses = lookup_host((host, 0)).await?;

        Ok(addresses.map(|address| address.ip()).collect())
    }

    fn read_os_release(&self) -> io::Result<String> {
        fs::read_to_string("/etc/os-release")
    }

    async fn show_podman_version(&self) -> io::Result<String> {
        let output = Command::new("podman")
            .arg("--version")
            // Podman fails without a config folder and the user `jacktv` doesn't have a home folder
            .env("XDG_CONFIG_HOME", "/")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await?;

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

async fn run_systemctl(arguments: &[&str]) -> io::Result<Output> {
    let output = Command::new("systemctl")
        .args(arguments)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await?;
    eprint!("{}", String::from_utf8_lossy(&output.stderr));

    Ok(output)
}

#[cfg(test)]
mod tests {
    mod show_unit;
    mod unit_state;
}
