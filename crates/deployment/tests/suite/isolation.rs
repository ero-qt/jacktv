use deployment::{Environment, JACKUI_URL, TunnelStatus, read_unit_values};
use serde_json::{Value, json};

use super::IMAGE;

const HOST_SERVICE_PORT: u16 = 18080;

#[test]
fn apps_cannot_reach_host_services() {
    let environment = Environment::start(&IMAGE);
    environment.run_ok(&format!(
        "systemd-run --property Type=notify podman system service --time 0 tcp://[::]:{HOST_SERVICE_PORT}"
    ));

    let network = environment.run_ok("podman network inspect jacktv");
    let network: Value = serde_json::from_str(&network).unwrap();
    let gateway = network[0]["subnets"][0]["gateway"].as_str().unwrap();
    let bridge = network[0]["network_interface"].as_str().unwrap();

    let link_local =
        environment.run_ok(&format!("ip -json -6 address show dev {bridge} scope link"));
    let link_local: Value = serde_json::from_str(&link_local).unwrap();
    let link_local = link_local[0]["addr_info"][0]["local"].as_str().unwrap();

    for address in [gateway.to_owned(), format!("[{link_local}%eth0]")] {
        let url = format!("http://{address}:{HOST_SERVICE_PORT}/_ping");

        assert_eq!(
            environment.request_from_outsider(&url).as_deref(),
            Some("OK"),
            "{url}"
        );
        assert_eq!(environment.request_from_apps(&url), None, "{url}");
    }
}

#[test]
fn ports_listen_on_loopback_only() {
    let environment = Environment::start(&IMAGE);
    let address = environment.address();

    let published_ports = read_unit_values("jacktv.pod", "PublishPort=");
    assert!(!published_ports.is_empty());

    for published_port in published_ports {
        let port = published_port.rsplit(':').nth(1).unwrap();
        let listeners = environment.run_ok(&format!(
            "ss --no-header --listening --tcp --numeric 'sport = :{port}' | awk '{{ print $4 }}'"
        ));
        assert_eq!(listeners, format!("127.0.0.1:{port}"));

        let connection = environment.run(&format!(
            "curl -sS --max-time 5 -o /dev/null http://{address}:{port}/"
        ));
        assert_ne!(connection.status, 0, "port {port} answers on {address}");
    }
}

#[test]
fn control_api_needs_key() {
    let environment = Environment::start(&IMAGE);

    assert_eq!(environment.read_vpn_status(None), 401);
    assert_eq!(environment.read_vpn_status(Some("wrong key")), 401);
    assert_eq!(
        environment.change_vpn_status(None, TunnelStatus::Stopped),
        401
    );

    assert_eq!(
        environment.read_vpn_status(Some(&environment.control_key)),
        200
    );
    assert!(environment.tunnel_works());
}

#[test]
fn jackui_finds_jackett() {
    let environment = Environment::start(&IMAGE);
    let credentials = json!({ "username": "admin", "password": environment.admin_password });

    let session = environment.run_ok(&format!(
        "curl -fsS --max-time 5 -d '{credentials}' {JACKUI_URL}/api/auth/login"
    ));
    let session: Value = serde_json::from_str(&session).unwrap();
    let token = session["access"].as_str().unwrap();

    environment.run_ok(&format!(
        "curl -fsS --max-time 30 -H 'Authorization: Bearer {token}' \
         '{JACKUI_URL}/api/search?q=example'"
    ));
}
