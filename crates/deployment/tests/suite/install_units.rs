use std::time::Duration;

use deployment::{DOMAIN, Environment, Output, PUBLIC_ADDRESS, wait_until};

use super::IMAGE;

const LINKS_DIR: &str = "/var/lib/jacktv/links";
const UNIT_DIR: &str = "/etc/containers/systemd";
const APP_UNITS: [&str; 4] = [
    "jacktv-vpn",
    "jacktv-postgres",
    "jacktv-jackett",
    "jacktv-jackui",
];

/// Boots a server where `jacktv install` doesn't have a question.
fn boot_with_saved_address() -> Environment {
    let environment = Environment::boot_before_install(&IMAGE);
    environment.run_ok(&format!(
        "mkdir /etc/jacktv && echo JACKTV_PUBLIC_IP={PUBLIC_ADDRESS} > /etc/jacktv/env"
    ));

    environment
}

/// Runs `jacktv install` in a terminal and returns the code of the link.
fn install_and_read_code(environment: &Environment) -> String {
    read_code(&environment.run_install_without_answers(""))
}

/// Reads the code of the link on the last line.
fn read_code(install: &Output) -> String {
    assert_eq!(install.status, 0, "{}", install.stdout);
    install
        .stdout
        .lines()
        .next_back()
        .and_then(|line| line.strip_prefix(&format!("https://{PUBLIC_ADDRESS}/#")))
        .unwrap_or_else(|| panic!("the last line isn't a link: {}", install.stdout))
        .to_owned()
}

/// Checks a link and returns the status code.
fn check_link(environment: &Environment, code: &str) -> String {
    environment
        .request_public(&format!(
            "-o /dev/null -w '%{{http_code}}' -H 'Content-Type: application/json' \
             -d '{{\"code\":\"{code}\"}}' https://{PUBLIC_ADDRESS}/api/links/check"
        ))
        .stdout
}

fn create_account(environment: &Environment, code: &str) -> String {
    environment
        .request_public(&format!(
            "-o /dev/null -w '%{{http_code}}' -H 'Content-Type: application/json' \
             -d '{{\"code\":\"{code}\",\"name\":\"ada\",\"password\":\"long enough password\"}}' \
             https://{PUBLIC_ADDRESS}/api/accounts"
        ))
        .stdout
}

/// Returns the ID of the current run of a unit.
fn read_run(environment: &Environment, unit: &str) -> String {
    environment.run_ok(&format!(
        "systemctl show --property InvocationID --value {unit}"
    ))
}

mod fresh_server {
    use super::*;

    #[test]
    fn opens_setup_page() {
        let environment = Environment::boot_before_install(&IMAGE);
        let _pebble = environment.prepare_install();

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 0, "{}", install.stderr);
        let page = environment.request_public(&format!("-f https://{PUBLIC_ADDRESS}/"));
        assert!(page.stdout.contains("<title>"), "{}", page.stderr);
        environment.assert_caddy_only_used_pebble();
        assert_eq!(environment.run_ok("systemctl is-enabled jacktv"), "enabled");
        assert_eq!(environment.unit_state("jacktv-vpn"), "inactive");
        assert_eq!(
            environment.run_ok(
                "stat -c '%n %U:%G %a' /etc/containers/systemd/Caddyfile \
                     /etc/polkit-1/rules.d/50-jacktv.rules /etc/tmpfiles.d/50-jacktv.conf \
                     /etc/systemd/system/jacktv.service"
            ),
            "/etc/containers/systemd/Caddyfile root:root 644\n\
             /etc/polkit-1/rules.d/50-jacktv.rules root:root 644\n\
             /etc/tmpfiles.d/50-jacktv.conf root:root 644\n\
             /etc/systemd/system/jacktv.service root:root 644"
        );
    }

    #[test]
    fn prints_link_last() {
        let environment = Environment::boot_before_install(&IMAGE);
        let _pebble = environment.prepare_install();

        let install = environment.run_install_in_terminal(&format!("{PUBLIC_ADDRESS}\\r\\r"));

        let code = read_code(&install);
        assert_eq!(code.len(), 64, "{code}");
        assert_eq!(
            environment.run_ok(&format!("stat -c '%U:%G %a' {LINKS_DIR} {LINKS_DIR}/*")),
            "jacktv:jacktv 700\njacktv:jacktv 600"
        );
        environment.run_ok(&format!(
            "journalctl --sync
             ! journalctl | grep -q {code} && ! grep -rq {code} /var/lib/jacktv /etc /run/jacktv"
        ));
        assert_eq!(create_account(&environment, &code), "201");
    }
}

mod second_run {
    use super::*;

    #[test]
    fn replaces_unused_link() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        let old_code = install_and_read_code(&environment);
        let runs = ["jacktv", "jacktv-caddy"].map(|unit| read_run(&environment, unit));

        let code = install_and_read_code(&environment);

        assert_eq!(check_link(&environment, &old_code), "404");
        assert_eq!(check_link(&environment, &code), "204");
        assert_eq!(
            ["jacktv", "jacktv-caddy"].map(|unit| read_run(&environment, unit)),
            runs
        );
    }

    #[test]
    fn prints_address_with_account() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        let code = install_and_read_code(&environment);
        assert_eq!(create_account(&environment, &code), "201");
        environment.run_ok(&format!("touch {LINKS_DIR}/other"));

        let install = environment.run_install_without_answers("");

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert!(
            install
                .stdout
                .ends_with(&format!("Setup page: https://{PUBLIC_ADDRESS}\r\n")),
            "{}",
            install.stdout
        );
        assert_eq!(environment.run_ok(&format!("ls {LINKS_DIR}")), "other");
    }
}

mod changed_file {
    use super::*;

    #[test]
    fn restarts_its_unit() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        environment.add_domain_to_hosts();
        assert_eq!(environment.run_install_without_terminal("").status, 0);
        let read_runs = || ["jacktv", "jacktv-caddy"].map(|unit| read_run(&environment, unit));

        let new_address = format!("--public-ip {PUBLIC_ADDRESS}");
        let new_domain = format!("--domain {DOMAIN}");
        let cases = [
            ("program", "touch /usr/local/bin/jacktv", "", [true, false]),
            (
                "jacktv.service",
                "echo '# old' >> /etc/systemd/system/jacktv.service",
                "",
                [true, false],
            ),
            (
                "jacktv-caddy.container",
                "echo '# old' >> /etc/containers/systemd/jacktv-caddy.container",
                "",
                [false, true],
            ),
            (
                "address",
                "echo JACKTV_PUBLIC_IP=203.0.113.5 > /etc/jacktv/env && systemctl restart jacktv",
                &new_address,
                [true, true],
            ),
            ("domain", "true", &new_domain, [false, true]),
        ];

        let restarts = cases.map(|(name, change, options, _)| {
            environment.run_ok(change);
            let old_runs = read_runs();

            let install = environment.run_install_without_terminal(options);

            assert_eq!(install.status, 0, "{name}: {}", install.stderr);
            let runs = read_runs();
            (name, [runs[0] != old_runs[0], runs[1] != old_runs[1]])
        });

        assert_eq!(
            restarts,
            cases.map(|(name, _, _, restarted)| (name, restarted))
        );
    }

    #[test]
    fn restarts_unit_that_just_started() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        assert_eq!(environment.run_install_without_terminal("").status, 0);
        // starts at the beginning of a second so that the change is in the same second
        environment.run_ok(
            "while [ $(date +%N | cut -c 1) != 0 ]; do sleep 0.02; done
             systemctl restart jacktv && touch /usr/local/bin/jacktv",
        );
        let old_run = read_run(&environment, "jacktv");

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert_ne!(read_run(&environment, "jacktv"), old_run);
    }
}

mod without_terminal {
    use super::*;

    #[test]
    fn prints_no_link() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert!(!install.stdout.contains('#'), "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Run 'sudo jacktv install' in a terminal"),
            "{}",
            install.stdout
        );
        environment.run_ok(&format!("! test -e {LINKS_DIR}"));
    }
}

mod no_certificate {
    use super::*;

    #[test]
    fn shows_reason() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        for port in [80, 443] {
            environment.vpn_server.block_port(port);
        }

        let install = environment.run_install_without_answers("");

        assert_eq!(install.status, 1, "{}", install.stdout);
        for text in [
            "error: https://198.51.100.1 doesn't answer with a valid certificate",
            // leaves out the rest of the error because Caddy tries the ports in a random order
            "Caddy: HTTP 40",
            "TCP ports 80 and 443 have to be reachable",
        ] {
            assert!(install.stdout.contains(text), "{}", install.stdout);
        }
        assert!(!install.stdout.contains('#'), "{}", install.stdout);
        environment.run_ok(&format!("! test -e {LINKS_DIR}"));

        environment.vpn_server.unblock_ports();
        let code = install_and_read_code(&environment);
        assert_eq!(check_link(&environment, &code), "204");
    }

    #[test]
    fn keeps_units_after_ctrl_c() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        for port in [80, 443] {
            environment.vpn_server.block_port(port);
        }

        let install = environment.run_install_while_waiting("", "printf '\\003'");

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Canceled. Everything that was installed stays."),
            "{}",
            install.stdout
        );
        assert_eq!(environment.unit_state("jacktv"), "active");
    }
}

mod failed_caddy_restart {
    use super::*;

    #[test]
    fn keeps_other_units() {
        const DROP_IN: &str = "/etc/containers/systemd/jacktv-caddy.container.d/broken.conf";

        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        assert_eq!(environment.run_install_without_terminal("").status, 0);
        environment.run_ok("systemctl start jacktv-pod");
        let read_runs = || ["jacktv", "jacktv-pod"].map(|unit| read_run(&environment, unit));
        let runs = read_runs();
        environment.write_file(DROP_IN, "[Service]\nExecStartPre=/bin/false\n");
        environment.run_ok(&format!(
            "for file in Caddyfile jacktv.pod; do echo '# old' >> {UNIT_DIR}/$file; done"
        ));

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 1, "{}", install.stdout);
        assert!(
            install.stderr.contains("jacktv-caddy.service"),
            "{}",
            install.stderr
        );
        assert_eq!(read_runs(), runs);
        assert_eq!(environment.unit_state("jacktv-pod"), "active");

        environment.run_ok(&format!("rm {DROP_IN}"));
        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert_eq!(environment.unit_state("jacktv-pod"), "inactive");
        assert_ne!(read_run(&environment, "jacktv"), runs[0]);
    }
}

mod other_program_on_port {
    use super::*;

    #[test]
    fn is_not_accepted() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        // has a valid certificate too
        environment.run_ok(
            "sed -i 's/reverse_proxy .*/respond \"other program\"/' /etc/jacktv-test/Caddyfile",
        );

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 1, "{}", install.stdout);
        assert_eq!(
            install.stderr,
            format!(
                "error: another program answers at https://{PUBLIC_ADDRESS} instead of jacktv\n\n\
                 Stop the program that uses TCP port 443 and run 'sudo jacktv install' again.\n"
            )
        );
    }
}

mod new_version {
    use super::*;

    fn wait_for_apps(environment: &Environment) {
        wait_until("the apps start", Duration::from_secs(240), || {
            environment
                .run("test -e /var/lib/jacktv/setup_finished")
                .status
                == 0
                && APP_UNITS
                    .iter()
                    .all(|unit| environment.unit_state(unit) == "active")
        });
    }

    #[test]
    fn only_restarts_what_changed() {
        let environment = boot_with_saved_address();
        let _pebble = environment.prepare_install();
        environment.run_ok(&format!(
            "install -d -m 700 /var/lib/jacktv /var/lib/jacktv/wireguard
             cat > /var/lib/jacktv/wireguard/wg0.conf <<'EOF'\n{}\nEOF",
            environment.vpn_server.client_config()
        ));
        assert_eq!(environment.run_install_as("root").status, 0);
        wait_for_apps(&environment);
        let read_runs = || APP_UNITS.map(|unit| read_run(&environment, unit));
        let first_runs = read_runs();

        // an older Caddyfile doesn't stop the apps
        let caddy_run = read_run(&environment, "jacktv-caddy");
        environment.run_ok(&format!("echo '# old' >> {UNIT_DIR}/Caddyfile"));
        assert_eq!(environment.run_install_as("root").status, 0);
        assert_eq!(read_runs(), first_runs);
        assert_ne!(read_run(&environment, "jacktv-caddy"), caddy_run);

        // restarts JackUI for a new limit because Podman only reads `jackui.env` at the start
        let jackui_run = read_run(&environment, "jacktv-jackui");
        environment.run_ok("sed -i /JACKUI_STREAM_MAX_GB/d /var/lib/jacktv/jackui.env");
        assert_eq!(environment.run_install_as("root").status, 0);
        wait_for_apps(&environment);
        assert_ne!(read_run(&environment, "jacktv-jackui"), jackui_run);
        let jackui = environment.run_ok("podman inspect jacktv-jackui");
        assert!(jackui.contains("JACKUI_STREAM_MAX_GB="), "{jackui}");

        // starts the apps with older units, like the version before an update
        environment.run_ok(&format!(
            "set -e
             systemctl stop jacktv jacktv-vpn jacktv-network
             podman network rm jacktv
             sed -i s/DisableDNS=true/DisableDNS=false/ {UNIT_DIR}/jacktv.network
             sed -i s/quad9/cloudflare/ {UNIT_DIR}/jacktv-vpn.container
             sed -i /JACKUI_DOWNLOAD_DIR/d {UNIT_DIR}/jacktv-jackui.container
             mkdir {UNIT_DIR}/jacktv-jackui.container.d
             printf '[Container]\nEnvironment=TZ=Europe/Berlin\n' \
                 > {UNIT_DIR}/jacktv-jackui.container.d/mine.conf
             rm /var/lib/jacktv/setup_finished
             systemctl daemon-reload
             systemctl start jacktv"
        ));
        wait_for_apps(&environment);
        let read_vpn = || environment.run_ok("podman inspect jacktv-vpn");
        assert!(read_vpn().contains("DNS_UPSTREAM_RESOLVERS=cloudflare"));

        let caddy_run = read_run(&environment, "jacktv-caddy");
        let install = environment.run_install_as("root");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert_eq!(read_run(&environment, "jacktv-caddy"), caddy_run);
        wait_until("the new unit runs", Duration::from_secs(240), || {
            let vpn = environment.run("podman inspect jacktv-vpn");
            vpn.stdout.contains("DNS_UPSTREAM_RESOLVERS=quad9")
        });
        wait_for_apps(&environment);
        assert_eq!(
            environment.run_ok("podman network inspect --format '{{.DNSEnabled}}' jacktv"),
            "false"
        );
        let jackui = environment.run_ok("podman inspect jacktv-jackui");
        for variable in ["TZ=Europe/Berlin", "JACKUI_DOWNLOAD_DIR=/data/downloads"] {
            assert!(jackui.contains(variable), "{variable}: {jackui}");
        }
        assert_eq!(environment.leaked_packets(), 0);

        // a run without changes keeps everything running
        let runs = read_runs();
        assert_eq!(environment.run_install_as("root").status, 0);
        assert_eq!(read_runs(), runs);
    }
}
