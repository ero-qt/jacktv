use std::sync::LazyLock;

use testcontainers::{Container, GenericImage, ImageExt, runners::SyncRunner};

use super::{NETWORK, build_image, read_address, read_unit_values, run_ok};

pub(crate) const ECHO_PORT: u16 = 18080;
pub(crate) const WIREGUARD_PORT: u16 = 51820;

pub(crate) const CLIENT_TUNNEL_ADDRESS: &str = "10.64.0.2";
const SERVER_TUNNEL_ADDRESS: &str = "10.64.0.1";

static IMAGE: LazyLock<GenericImage> = LazyLock::new(|| build_image("vpn-server.Containerfile"));

/// A WireGuard server and an HTTP server that returns the address of each client.
///
/// The HTTP server is reachable from the bridge too, so a request shows which way it took.
pub(crate) struct VpnServer {
    container: Container<GenericImage>,
    pub(crate) address: String,
}

impl VpnServer {
    pub(crate) fn start() -> Self {
        let container = IMAGE
            .clone()
            .with_network(NETWORK)
            .with_cap_add("NET_ADMIN")
            .with_host_config_modifier(|host_config| {
                let ip_forward = ("net.ipv4.ip_forward".to_owned(), "1".to_owned());
                host_config.sysctls = Some([ip_forward].into());
            })
            .with_cmd([
                "python3".to_owned(),
                "/etc/jacktv-test/echo-server.py".to_owned(),
                ECHO_PORT.to_string(),
            ])
            .start()
            .expect("the VPN server should start");

        let address = read_address(&container);
        let server = Self { container, address };

        server.run_ok("umask 077; wg genkey > /root/server.key; wg genkey > /root/client.key");
        let ping_target = &read_unit_values(
            "jacktv-vpn.container",
            "Environment=HEALTH_ICMP_TARGET_IPS=",
        )[0];
        server.run_ok(&format!(
            "nft --define server={SERVER_TUNNEL_ADDRESS} --define client={CLIENT_TUNNEL_ADDRESS} \
             --define ping_target={ping_target} --file /etc/jacktv-test/vpn-server.nft"
        ));
        server.start_wireguard();

        server
    }

    pub(crate) fn echo_url(&self) -> String {
        format!("http://{}:{ECHO_PORT}/", self.address)
    }

    pub(crate) fn start_wireguard(&self) {
        self.run_ok(&format!(
            "ip link add wg0 type wireguard
             wg set wg0 listen-port {WIREGUARD_PORT} private-key /root/server.key \
                 peer $(wg pubkey < /root/client.key) allowed-ips {CLIENT_TUNNEL_ADDRESS}/32
             ip address add {SERVER_TUNNEL_ADDRESS}/24 dev wg0
             ip link set wg0 up"
        ));
    }

    pub(crate) fn stop_wireguard(&self) {
        self.run_ok("ip link delete wg0");
    }

    /// Returns the `wg0.conf` that a VPN provider would give its customer.
    pub(crate) fn client_config(&self) -> String {
        let private_key = self.run_ok("cat /root/client.key");
        let public_key = self.run_ok("wg pubkey < /root/server.key");

        format!(
            "[Interface]\n\
             PrivateKey = {private_key}\n\
             Address = {CLIENT_TUNNEL_ADDRESS}/32\n\
             \n\
             [Peer]\n\
             PublicKey = {public_key}\n\
             Endpoint = {}:{WIREGUARD_PORT}\n\
             AllowedIPs = 0.0.0.0/0\n",
            self.address
        )
    }

    fn run_ok(&self, command: &str) -> String {
        run_ok(&self.container, &format!("set -e; {command}"))
    }
}
