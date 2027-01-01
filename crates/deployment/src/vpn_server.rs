use std::sync::LazyLock;

use testcontainers::{Container, GenericImage, ImageExt, runners::SyncRunner};

use super::{NETWORK, build_image, read_address, read_unit_values, run, run_ok};

pub const ECHO_PORT: u16 = 18080;
pub const WIREGUARD_PORT: u16 = 51820;

pub const CLIENT_TUNNEL_ADDRESS: &str = "10.64.0.2";
const WHOAMI_PORT: u16 = 80;
/// Source address of requests that go through the VPN to port `WHOAMI_PORT`, from a range for
/// documentation (RFC 5737).
pub const EXIT_ADDRESS: &str = "203.0.113.1";
const SERVER_TUNNEL_ADDRESS: &str = "10.64.0.1";

static IMAGE: LazyLock<GenericImage> = LazyLock::new(|| build_image("vpn-server.Containerfile"));

/// A WireGuard server and an HTTP server that returns the address of each client.
///
/// The HTTP server is reachable from the bridge too, so a request shows which way it took.
pub struct VpnServer {
    pub(super) container: Container<GenericImage>,
    pub address: String,
}

/// Starts an HTTP server at the address of an environment. It returns the address of each client.
pub(crate) fn start_whoami_server(environment: &str) -> Container<GenericImage> {
    start_server(environment, echo_command(WHOAMI_PORT))
}

/// Starts an HTTP server on `127.0.0.1:8080` of an environment. It returns the `X-Forwarded-For`
/// headers of each request.
pub(crate) fn start_forwarded_for_server(environment: &str) -> Container<GenericImage> {
    let command = ["python3", "/etc/jacktv-test/forwarded-for-server.py"];

    start_server(environment, command)
}

fn start_server(
    environment: &str,
    command: impl IntoIterator<Item = impl Into<String>>,
) -> Container<GenericImage> {
    IMAGE
        .clone()
        .with_network(format!("container:{environment}"))
        .with_cmd(command)
        .start()
        .expect("the HTTP server should start")
}

fn echo_command(port: u16) -> [String; 3] {
    [
        "python3".to_owned(),
        "/etc/jacktv-test/echo-server.py".to_owned(),
        port.to_string(),
    ]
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
            .with_cmd(echo_command(ECHO_PORT))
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
             --define ping_target={ping_target} --define exit={EXIT_ADDRESS} \
             --define whoami_port={WHOAMI_PORT} --file /etc/jacktv-test/vpn-server.nft"
        ));
        server.start_wireguard();

        server
    }

    /// Sends a `GET` request with the header `header_name: header_value` from the VPN server and
    /// returns the body.
    pub fn request(&self, url: &str, (header_name, header_value): (&str, &str)) -> String {
        // accepts any certificate because this server doesn't have the root certificate
        let output = run(
            &self.container,
            &format!(
                "python3 -c '
import ssl, sys, urllib.request
request = urllib.request.Request(sys.argv[1], headers={{sys.argv[2]: sys.argv[3]}})
context = ssl.create_default_context()
context.check_hostname = False
context.verify_mode = ssl.CERT_NONE
print(urllib.request.urlopen(request, timeout=10, context=context).read().decode(), end=\"\")
' '{url}' '{header_name}' '{header_value}'"
            ),
        );
        assert_eq!(output.status, 0, "{url}: {}", output.stderr);

        output.stdout
    }

    /// Rejects the connections from this server and Pebble to a port of other servers.
    pub fn block_port(&self, port: u16) {
        self.run_ok(&format!(
            "nft 'add table ip blocked
             add chain ip blocked output {{ type filter hook output priority filter; }}
             add rule ip blocked output tcp dport {port} reject with tcp reset'"
        ));
    }

    /// Allows the connections that `block_port` rejects.
    pub fn unblock_ports(&self) {
        self.run_ok("nft delete table ip blocked");
    }

    pub fn echo_url(&self) -> String {
        format!("http://{}:{ECHO_PORT}/", self.address)
    }

    pub fn start_wireguard(&self) {
        self.run_ok(&format!(
            "ip link add wg0 type wireguard
             wg set wg0 listen-port {WIREGUARD_PORT} private-key /root/server.key \
                 peer $(wg pubkey < /root/client.key) allowed-ips {CLIENT_TUNNEL_ADDRESS}/32
             ip address add {SERVER_TUNNEL_ADDRESS}/24 dev wg0
             ip link set wg0 up"
        ));
    }

    pub fn stop_wireguard(&self) {
        self.run_ok("ip link delete wg0");
    }

    /// Returns the `wg0.conf` that a VPN provider would give its customer.
    pub fn client_config(&self) -> String {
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
