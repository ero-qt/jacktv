use deployment::{Environment, UNITS};

use super::IMAGE;

#[test]
fn quadlet_and_systemd_accept_units() {
    let environment = Environment::boot(&IMAGE);

    environment.run_ok("/usr/lib/systemd/system-generators/podman-system-generator --dryrun");

    let services = UNITS
        .map(|unit| format!("/run/systemd/generator/{unit}.service"))
        .join(" ");
    let findings = environment.run_ok(&format!("systemd-analyze verify {services} 2>&1"));
    assert_eq!(findings, "");
}

#[test]
fn nothing_starts_after_daemon_reload() {
    let environment = Environment::boot(&IMAGE);

    environment.run_ok("systemctl daemon-reload");

    for unit in UNITS {
        assert_eq!(environment.unit_state(unit), "inactive", "{unit}");
    }
    assert_eq!(environment.containers(), Vec::<String>::new());
}

#[test]
fn systemd_accepts_page_units() {
    let environment = Environment::boot(&IMAGE);

    // creates the program because systemd-analyze looks for the file in `ExecStart`
    environment.run_ok(
        "set -e
         install -m 755 /dev/null /usr/local/bin/jacktv
         install -m 644 /etc/containers/systemd/jacktv.service /etc/systemd/system",
    );

    let findings = environment.run_ok(
        "systemd-analyze verify /run/systemd/generator/jacktv-caddy.service \
         /etc/systemd/system/jacktv.service 2>&1",
    );
    assert_eq!(findings, "");
}
