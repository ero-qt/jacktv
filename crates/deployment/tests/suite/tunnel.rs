use std::time::Duration;

use deployment::{
    CLIENT_TUNNEL_ADDRESS, ECHO_PORT, Environment, TunnelStatus, WIREGUARD_PORT, wait_until,
};

use super::IMAGE;

#[test]
fn requests_and_dns_leave_through_tunnel() {
    let environment = Environment::start(&IMAGE);
    let echo_url = environment.vpn_server.echo_url();

    assert_eq!(
        environment.request_from_apps(&echo_url).as_deref(),
        Some(CLIENT_TUNNEL_ADDRESS)
    );
    assert_eq!(
        environment.run_ok(&format!(
            "curl -fsS --max-time 5 --proxy http://127.0.0.1:8888 {echo_url}"
        )),
        CLIENT_TUNNEL_ADDRESS
    );
    assert!(environment.resolve_from_apps("example.com"));
    assert_eq!(environment.leaked_packets(), 0);
}

#[test]
fn apps_have_no_route_when_tunnel_is_down() {
    let environment = Environment::start(&IMAGE);
    let echo_url = environment.vpn_server.echo_url();
    assert!(environment.resolve_from_apps("example.com"));

    environment.set_tunnel(TunnelStatus::Stopped);
    assert_eq!(environment.request_from_apps(&echo_url), None);
    // uses another name because Gluetun caches the first one
    assert!(!environment.resolve_from_apps("example.org"));
    assert_eq!(environment.leaked_packets(), 0);
    assert!(environment.request_from_outsider(&echo_url).is_some());

    environment.set_tunnel(TunnelStatus::Running);
    wait_for_tunnel(&environment);
    wait_until("the other name resolves", Duration::from_secs(60), || {
        environment.resolve_from_apps("example.org")
    });
}

#[test]
fn proxy_returns_own_error_when_tunnel_is_down() {
    let environment = Environment::boot(&IMAGE);
    let echo_url = environment.vpn_server.echo_url();
    environment.run_ok("systemctl start jacktv-vpn");

    environment.set_tunnel(TunnelStatus::Stopped);
    let response = environment.run_ok(&format!(
        "curl -sS --max-time 60 -w '%{{http_code}}' --proxy http://127.0.0.1:8888 {echo_url}"
    ));

    // `jacktv` compares the proxy's response with this text
    assert_eq!(response, "server error\n500");
}

#[test]
fn apps_have_no_route_when_vpn_server_is_gone() {
    let environment = Environment::start(&IMAGE);
    let echo_url = environment.vpn_server.echo_url();

    environment.vpn_server.stop_wireguard();
    assert_eq!(environment.request_from_apps(&echo_url), None);
    assert_eq!(environment.leaked_packets(), 0);
    assert!(environment.request_from_outsider(&echo_url).is_some());

    environment.vpn_server.start_wireguard();
    wait_for_tunnel(&environment);
}

#[test]
fn open_connections_stay_inside_tunnel_during_reconnect() {
    let environment = Environment::start(&IMAGE);
    let server_address = &environment.vpn_server.address;

    // imitates the moment of a reconnect when the tunnel address exists but Gluetun's routing rule
    // doesn't
    let output = environment.run_in_app_network(&format!(
        "bash -euc '
            exec 3<> /dev/tcp/{server_address}/{ECHO_PORT}
            ip rule delete not fwmark {WIREGUARD_PORT} table {WIREGUARD_PORT}
            printf x >&3
        '"
    ));

    assert_eq!(output.status, 0, "{}", output.stderr);
    assert_eq!(environment.leaked_packets(), 0);
}

#[test]
fn counter_sees_container_next_to_vpn() {
    let environment = Environment::boot(&IMAGE);
    environment.run_ok("systemctl start jacktv-network");

    let answer = environment.request_from_outsider(&environment.vpn_server.echo_url());

    assert!(answer.is_some());
    assert!(environment.leaked_packets() > 0);
}

#[test]
fn apps_wait_until_tunnel_is_up() {
    let apps = ["jacktv-postgres", "jacktv-jackett", "jacktv-jackui"];
    let environment = Environment::boot(&IMAGE);
    environment.vpn_server.stop_wireguard();

    environment.run_ok("systemctl start --no-block jacktv-jackett jacktv-jackui");
    wait_until("Gluetun answers", Duration::from_secs(60), || {
        environment.read_vpn_status(Some(&environment.control_key)) == 200
    });
    assert_eq!(environment.unit_state("jacktv-vpn"), "activating");
    let containers = environment.containers();
    assert!(
        !containers.iter().any(|name| apps.contains(&name.as_str())),
        "{containers:?}"
    );

    environment.vpn_server.start_wireguard();
    wait_until("all apps start", Duration::from_secs(90), || {
        apps.iter()
            .all(|app| environment.unit_state(app) == "active")
    });
}

fn wait_for_tunnel(environment: &Environment) {
    wait_until("the tunnel comes back", Duration::from_secs(120), || {
        environment.tunnel_works()
    });
}
