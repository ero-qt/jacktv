use std::{thread, time::Duration};

use deployment::{Environment, UNITS, wait_until};
use serde_json::Value;

use super::IMAGE;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    JackuiDied,
    PostgresGotStopSignal,
    PostgresShutDown,
    PostgresDied,
}

const CLEAN_SHUTDOWN: [Step; 4] = [
    Step::JackuiDied,
    Step::PostgresGotStopSignal,
    Step::PostgresShutDown,
    Step::PostgresDied,
];

#[test]
fn everything_stops_when_vpn_container_is_killed() {
    let environment = Environment::start(&IMAGE);
    let kill_time = read_clock(&environment);

    environment.run_ok("podman kill jacktv-vpn");

    expect_everything_stays_off(&environment);
    assert_eq!(read_step_order(&environment, kill_time), CLEAN_SHUTDOWN);

    environment.start_apps();
    let unclean_shutdowns =
        environment.run_ok("journalctl | grep --count 'not properly shut down' || true");
    assert_eq!(unclean_shutdowns, "0");
}

#[test]
fn everything_stops_when_podman_restarts_vpn_container() {
    let environment = Environment::start(&IMAGE);
    let restart_time = read_clock(&environment);

    // ignores the exit code because systemd can remove the container during the restart
    environment.run("podman restart jacktv-vpn");

    expect_everything_stays_off(&environment);
    assert_eq!(read_step_order(&environment, restart_time), CLEAN_SHUTDOWN);
}

#[test]
fn everything_stops_when_vpn_unit_stops() {
    let environment = Environment::start(&IMAGE);

    environment.run_ok("systemctl stop jacktv-vpn");
    expect_everything_stays_off(&environment);

    environment.start_apps();
}

#[test]
fn everything_stops_when_infra_container_is_killed() {
    let environment = Environment::start(&IMAGE);

    environment.run_ok("podman kill jacktv-infra");
    expect_everything_stays_off(&environment);

    environment.start_apps();
}

#[test]
fn everything_stops_when_tunnel_never_comes_up() {
    let environment = Environment::boot(&IMAGE);
    environment.vpn_server.stop_wireguard();
    environment.run_ok(
        "mkdir -p /run/systemd/system/jacktv-vpn.service.d
         printf '[Service]\nTimeoutStartSec=20\n' \
             > /run/systemd/system/jacktv-vpn.service.d/timeout.conf
         systemctl daemon-reload",
    );

    let start = environment.run("systemctl start jacktv-jackett jacktv-jackui");

    assert_ne!(start.status, 0);
    expect_everything_stays_off(&environment);
    assert_eq!(environment.leaked_packets(), 0);
}

#[test]
fn stopping_app_has_no_way_out_without_vpn_container() {
    let environment = Environment::start(&IMAGE);
    let echo_url = environment.vpn_server.echo_url();
    let jackui = environment.main_process("jacktv-jackui");
    freeze(&environment, "jacktv-jackui");

    // restarts the container instead of killing it because Gluetun only removes the tunnel when it
    // gets a stop signal
    environment.run("podman restart jacktv-vpn");
    wait_until("only the apps are left", Duration::from_secs(30), || {
        environment.unit_state("jacktv-jackui") == "deactivating"
            && !environment.containers().contains(&"jacktv-vpn".to_owned())
    });

    let request =
        environment.run_in_network_of(&jackui, &format!("curl -sS --max-time 5 {echo_url}"));
    assert_ne!(request.status, 0, "{}", request.stdout);
    assert_eq!(environment.leaked_packets(), 0);
    assert_eq!(environment.unit_state("jacktv-jackui"), "deactivating");
}

#[test]
fn postgres_gets_30_seconds_to_stop() {
    let environment = Environment::start(&IMAGE);
    freeze(&environment, "jacktv-postgres");
    let kill_time = read_clock(&environment);

    environment.run_ok("podman kill jacktv-vpn");
    wait_until_everything_is_off(&environment);

    // starts at JackUI's end because systemd stops Postgres after JackUI
    let stop_time = read_time_of(&environment, kill_time, Step::PostgresDied)
        - read_time_of(&environment, kill_time, Step::JackuiDied);
    assert!((30..40).contains(&stop_time.as_secs()), "{stop_time:?}");
}

#[test]
fn jackui_gets_75_seconds_to_stop() {
    let environment = Environment::start(&IMAGE);
    freeze(&environment, "jacktv-jackui");
    let kill_time = read_clock(&environment);

    environment.run_ok("podman kill jacktv-vpn");
    wait_until_everything_is_off(&environment);

    let stop_time = read_time_of(&environment, kill_time, Step::JackuiDied);
    assert!((75..85).contains(&stop_time.as_secs()), "{stop_time:?}");
    assert_eq!(read_step_order(&environment, kill_time), CLEAN_SHUTDOWN);
}

fn wait_until_everything_is_off(environment: &Environment) {
    wait_until("everything stops", Duration::from_secs(120), || {
        list_everything_on(environment).is_empty()
    });
}

fn expect_everything_stays_off(environment: &Environment) {
    wait_until_everything_is_off(environment);

    // looks again later because Podman could start the VPN container without its unit
    thread::sleep(Duration::from_secs(10));
    assert_eq!(list_everything_on(environment), Vec::<String>::new());
}

/// Lists the containers and the units that aren't off, without the network because it stays on.
fn list_everything_on(environment: &Environment) -> Vec<String> {
    let units = UNITS
        .into_iter()
        .filter(|unit| *unit != "jacktv-network")
        .map(|unit| (unit, environment.unit_state(unit)))
        .filter(|(_, state)| !matches!(state.as_str(), "inactive" | "failed"))
        .map(|(unit, state)| format!("{unit}.service is {state}"));

    environment.containers().into_iter().chain(units).collect()
}

/// Stops the main process of a container from reacting to the stop signal.
fn freeze(environment: &Environment, container: &str) {
    let process = environment.main_process(container);
    environment.run_ok(&format!("kill -STOP {process}"));
}

fn read_clock(environment: &Environment) -> Duration {
    // reads nanoseconds because `%6N` leaves out leading zeros in uutils 0.10 on Ubuntu 26.04
    let nanoseconds = environment.run_ok("date +%s%N");

    Duration::from_nanos(nanoseconds.parse().unwrap())
}

fn read_step_order(environment: &Environment, since: Duration) -> Vec<Step> {
    read_steps(environment, since)
        .into_iter()
        .map(|(step, _)| step)
        .collect()
}

fn read_time_of(environment: &Environment, since: Duration, step: Step) -> Duration {
    read_steps(environment, since)
        .into_iter()
        .find_map(|(other, time)| (other == step).then_some(time))
        .unwrap_or_else(|| panic!("{step:?} isn't in the journal"))
}

/// Finds the steps of the shutdown in the journal and returns when each one happened.
fn read_steps(environment: &Environment, since: Duration) -> Vec<(Step, Duration)> {
    let journal = environment.run_ok(&format!(
        "journalctl --since @{}.{:06} --output json \
         --output-fields MESSAGE,PODMAN_EVENT,PODMAN_NAME",
        since.as_secs(),
        since.subsec_micros()
    ));

    journal
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter_map(|entry| {
            let step = read_step(&entry)?;
            let microseconds = entry["__REALTIME_TIMESTAMP"].as_str().unwrap();
            let time = Duration::from_micros(microseconds.parse().unwrap());

            Some((step, time.saturating_sub(since)))
        })
        .collect()
}

fn read_step(entry: &Value) -> Option<Step> {
    if entry["PODMAN_EVENT"] == "died" {
        return match entry["PODMAN_NAME"].as_str()? {
            "jacktv-jackui" => Some(Step::JackuiDied),
            "jacktv-postgres" => Some(Step::PostgresDied),
            _ => None,
        };
    }

    let message = entry["MESSAGE"].as_str()?;
    if message.contains("received fast shutdown request") {
        Some(Step::PostgresGotStopSignal)
    } else if message.contains("database system is shut down") {
        Some(Step::PostgresShutDown)
    } else {
        None
    }
}
