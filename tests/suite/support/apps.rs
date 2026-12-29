use std::time::Duration;

use serde_json::Value;

use super::{CLIENT_TUNNEL_ADDRESS, Environment, Output, read_unit_values, wait_until};

pub(crate) const JACKUI_URL: &str = "http://127.0.0.1:8989";

#[derive(Clone, Copy)]
pub(crate) enum TunnelStatus {
    Running,
    Stopped,
}

impl Environment {
    /// Starts the apps and waits until JackUI answers.
    pub(crate) fn start_apps(&self) {
        self.run_ok("systemctl start jacktv-jackett jacktv-jackui");

        wait_until("the tunnel works", Duration::from_secs(60), || {
            self.tunnel_works()
        });
        wait_until("JackUI is healthy", Duration::from_secs(60), || {
            self.run(&format!("curl -fsS --max-time 5 {JACKUI_URL}/healthz"))
                .status
                == 0
        });
    }

    pub(super) fn save_jackett_api_key(&self) {
        let mut api_key = None;
        wait_until(
            "Jackett creates its API key",
            Duration::from_secs(60),
            || {
                api_key = self.read_jackett_api_key();
                api_key.is_some()
            },
        );

        self.run_ok(&format!(
            "echo JACKETT_API_KEY={} >> /var/lib/jacktv/jackui.env",
            api_key.unwrap()
        ));
    }

    fn read_jackett_api_key(&self) -> Option<String> {
        let config = self.run("podman exec jacktv-jackett cat /config/Jackett/ServerConfig.json");
        let config: Value = serde_json::from_str(&config.stdout).ok()?;

        config["APIKey"].as_str().map(str::to_owned)
    }

    pub(crate) fn tunnel_works(&self) -> bool {
        self.request_from_apps(&self.vpn_server.echo_url())
            .is_some_and(|address| address == CLIENT_TUNNEL_ADDRESS)
    }

    /// Sends a request from the network that all apps share and returns the body.
    pub(crate) fn request_from_apps(&self, url: &str) -> Option<String> {
        let output = self.run_in_app_network(&format!("curl -gfsS --max-time 5 '{url}'"));

        (output.status == 0).then_some(output.stdout)
    }

    pub(crate) fn run_in_app_network(&self, command: &str) -> Output {
        self.run_in_network_of(&self.main_process("jacktv-jackett"), command)
    }

    pub(crate) fn run_in_network_of(&self, process: &str, command: &str) -> Output {
        self.run(&format!("nsenter --net --target {process} {command}"))
    }

    pub(crate) fn main_process(&self, container: &str) -> String {
        self.run_ok(&format!(
            "podman inspect --format '{{{{.State.Pid}}}}' {container}"
        ))
    }

    pub(crate) fn resolve_from_apps(&self, name: &str) -> bool {
        self.run(&format!(
            "timeout 20 podman exec jacktv-postgres getent hosts {name}"
        ))
        .status
            == 0
    }

    /// Sends a request from a container on the same network that isn't behind the VPN.
    ///
    /// Repeats the request because the container can't use its IPv6 address in the first 2 seconds.
    pub(crate) fn request_from_outsider(&self, url: &str) -> Option<String> {
        let image = &read_unit_values("jacktv-postgres.container", "Image=")[0];
        let output = self.run(&format!(
            "podman run --rm --network jacktv --entrypoint timeout {image} \
             10 sh -c \"until wget -q -T 5 -O - '{url}'; do sleep 1; done\""
        ));

        (output.status == 0).then_some(output.stdout)
    }

    pub(crate) fn set_tunnel(&self, status: TunnelStatus) {
        assert_eq!(self.change_vpn_status(Some(&self.control_key), status), 200);
    }

    /// Starts or stops the tunnel through Gluetun's control server and returns the status code.
    pub(crate) fn change_vpn_status(&self, key: Option<&str>, status: TunnelStatus) -> u16 {
        let status = match status {
            TunnelStatus::Running => "running",
            TunnelStatus::Stopped => "stopped",
        };

        self.request_vpn_status(key, &format!(r#"-X PUT -d '{{"status":"{status}"}}'"#))
    }

    pub(crate) fn read_vpn_status(&self, key: Option<&str>) -> u16 {
        self.request_vpn_status(key, "")
    }

    fn request_vpn_status(&self, key: Option<&str>, arguments: &str) -> u16 {
        let header = key.map_or_else(String::new, |key| format!("-H 'X-API-Key: {key}'"));
        let output = self.run(&format!(
            "curl -sS --max-time 30 -o /dev/null -w '%{{http_code}}' {header} {arguments} \
             http://127.0.0.1:8000/v1/vpn/status"
        ));

        output.stdout.parse().unwrap()
    }
}
