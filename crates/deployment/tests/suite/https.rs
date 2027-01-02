use std::time::Duration;

use deployment::{
    ADMIN_NAME, ADMIN_PASSWORD, DOMAIN, EXIT_ADDRESS, Environment, PROGRAM_SOCKET, PROGRAM_URL,
    PUBLIC_ADDRESS, wait_until,
};
use serde_json::Value;

use super::{
    IMAGE,
    program::{APP_UNITS, wait_for_result, wait_for_status},
};

const FORGED_HEADER: (&str, &str) = ("X-Forwarded-For", "192.0.2.7");

/// Returns what `openssl x509` prints about the certificate of the page.
fn read_certificate(environment: &Environment, option: &str) -> String {
    let connection = environment.connect_public("");

    environment
        .run(&format!(
            "openssl x509 -noout {option} <<'EOF'\n{}\nEOF",
            connection.stdout
        ))
        .stdout
}

fn log_in(environment: &Environment) {
    let login = environment.request_public(&format!(
        "-c /tmp/cookies -o /dev/null -w '%{{http_code}}' -H 'Content-Type: application/json' \
         -d '{{\"name\":\"{ADMIN_NAME}\",\"password\":\"{ADMIN_PASSWORD}\"}}' \
         https://{PUBLIC_ADDRESS}/api/login"
    ));

    assert_eq!(login.stdout, "204", "{}", login.stderr);
}

fn read_caddy_log(environment: &Environment) -> String {
    environment.run_ok("journalctl --no-pager --unit jacktv-caddy")
}

/// Stops Caddy and returns its log with the lines of all requests.
fn stop_caddy(environment: &Environment) -> String {
    environment.run_ok("systemctl stop jacktv-caddy");

    // waits for Caddy's last line because lines get to the journal with a delay
    let mut log = String::new();
    wait_until("the log is complete", Duration::from_secs(10), || {
        log = read_caddy_log(environment);
        log.contains("shutdown complete")
    });

    log
}

fn read_unit_number(environment: &Environment, unit: &str, property: &str) -> u64 {
    environment
        .run_ok(&format!(
            "systemctl show --property {property} --value {unit}"
        ))
        .parse()
        .unwrap()
}

fn assert_caddy_fails(environment: &Environment) {
    const ERROR: &str = "JACKTV_PUBLIC_IP isn't an IPv4 address";

    environment.run("systemctl start jacktv jacktv-caddy");

    // waits for the 6th try because systemd gives up after 5 starts within 10 seconds
    wait_until("Caddy fails 6 times", Duration::from_secs(60), || {
        read_caddy_log(environment).matches(ERROR).count() >= 6
    });
    let sockets = environment.run_ok("ss -Hlntu 'sport = :80 or sport = :443'");
    assert_eq!(sockets, "");

    assert_eq!(environment.unit_state("jacktv"), "active");
    let log = environment.program_log();
    assert!(log.contains(ERROR), "{log}");
}

#[test]
fn serves_page_with_certificate() {
    let environment = Environment::boot_with_program(&IMAGE);
    let _program = environment.start_public_page();

    let page = environment.request_public(&format!("-f https://{PUBLIC_ADDRESS}/"));

    assert_eq!(page.status, 0, "{}", page.stderr);
    assert!(page.stdout.contains("<title>"), "{}", page.stdout);
    assert_eq!(
        page.stdout.trim_end(),
        environment.run_ok(&format!(
            "curl -fsS --unix-socket {PROGRAM_SOCKET} {PROGRAM_URL}"
        ))
    );
    assert_eq!(environment.unit_state("jacktv-vpn"), "inactive");
}

mod certificate {
    use super::*;

    #[test]
    fn expires_within_7_days() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        assert_eq!(
            read_certificate(&environment, "-checkend 604800").trim_end(),
            "Certificate will expire"
        );
    }

    #[test]
    fn only_needs_port_80() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.vpn_server.block_port(443);

        environment.start_public_page();
    }

    #[test]
    fn only_needs_port_443() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.vpn_server.block_port(80);

        environment.start_public_page();
    }
}

mod client_without_server_name {
    use super::*;

    #[test]
    fn gets_valid_certificate() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let connection = environment.connect_public(&format!(
            "-noservername -verify_ip {PUBLIC_ADDRESS} -verify_return_error"
        ));

        assert!(
            connection.stdout.contains("Verify return code: 0 (ok)"),
            "{}",
            connection.stdout
        );
    }
}

mod key_exchange {
    use super::*;

    #[test]
    fn uses_x25519mlkem768() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let connection = environment.connect_public("");

        assert!(
            connection
                .stdout
                .contains("Negotiated TLS1.3 group: X25519MLKEM768"),
            "{}",
            connection.stdout
        );
    }
}

mod http_request {
    use super::*;

    #[test]
    fn leads_to_https() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let response = environment.request_public(&format!(
            "-o /dev/null -w '%{{http_code}} %{{redirect_url}}' \
             'http://{PUBLIC_ADDRESS}/some/path?a=1'"
        ));

        assert_eq!(
            response.stdout,
            format!("308 https://{PUBLIC_ADDRESS}/some/path?a=1")
        );
    }
}

mod forged_forwarded_for {
    use super::*;

    #[test]
    fn whoami_returns_caller_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();
        let caller = &environment.vpn_server;

        let address = caller.request(&format!("http://{PUBLIC_ADDRESS}/whoami"), FORGED_HEADER);

        assert_eq!(address, caller.address);
    }

    #[test]
    fn program_gets_caller_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();
        let _server = environment.replace_program_with_forwarded_for_server();
        let caller = &environment.vpn_server;

        let addresses = caller.request(&format!("https://{PUBLIC_ADDRESS}/"), FORGED_HEADER);

        assert_eq!(addresses, caller.address);
    }

    #[test]
    fn does_not_give_new_login_tries() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let statuses: Vec<_> = (1..=11)
            .map(|last_byte| {
                let login = environment.request_public(&format!(
                    "-o /dev/null -w '%{{http_code}}' -H 'Content-Type: application/json' \
                     -H 'X-Forwarded-For: 192.0.2.{last_byte}' \
                     -d '{{\"name\":\"{ADMIN_NAME}\",\"password\":\"wrong password\"}}' \
                     https://{PUBLIC_ADDRESS}/api/login"
                ));
                login.stdout
            })
            .collect();

        assert_eq!(statuses[..10], ["401"; 10]);
        assert_eq!(statuses[10], "429");
    }
}

mod login {
    use super::*;

    #[test]
    fn works_with_secure_cookie() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        log_in(&environment);

        let cookies = environment.run_ok("cat /tmp/cookies");
        let cookie = cookies
            .lines()
            .find(|line| line.contains("__Host-jacktv"))
            .expect("curl should save the cookie");
        // checks the 4th field because curl writes `TRUE` there for a `Secure` cookie
        assert_eq!(cookie.split('\t').nth(3), Some("TRUE"));

        let account = environment.request_public(&format!(
            "-f -b /tmp/cookies https://{PUBLIC_ADDRESS}/api/me"
        ));
        let account: Value = serde_json::from_str(&account.stdout).unwrap();
        assert_eq!(account["name"], ADMIN_NAME);
    }

    #[test]
    fn stays_out_of_log() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        log_in(&environment);

        let log = stop_caddy(&environment);
        assert!(!log.contains("/api/login"), "{log}");
    }
}

mod other_host {
    use super::*;

    #[test]
    fn gets_no_page() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let response = environment.request_public(&format!(
            "-w '%{{size_download}}' -H 'Host: example.com' https://{PUBLIC_ADDRESS}/"
        ));

        assert_eq!(response.stdout, "0", "{}", response.stderr);
    }
}

mod domain {
    use super::*;

    #[test]
    fn opens_setup_page() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();

        let page = environment.request_public(&format!("-f https://{DOMAIN}/"));

        assert_eq!(page.status, 0, "{}", page.stderr);
        assert!(page.stdout.contains("<title>"), "{}", page.stdout);
    }

    #[test]
    fn is_in_all_redirects() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();

        // browsers remember a 308, so the address would still lead to a domain that was removed
        for (url, status) in [
            (format!("http://{DOMAIN}"), 308),
            (format!("http://{PUBLIC_ADDRESS}"), 307),
            (format!("https://{PUBLIC_ADDRESS}"), 307),
        ] {
            let response = environment.request_public(&format!(
                "-o /dev/null -w '%{{http_code}} %{{redirect_url}}' '{url}/some/path?a=1'"
            ));

            assert_eq!(
                response.stdout,
                format!("{status} https://{DOMAIN}/some/path?a=1"),
                "{url}: {}",
                response.stderr
            );
        }

        let log = stop_caddy(&environment);
        for private in ["/some/path", &environment.address()] {
            assert!(!log.contains(private), "{log}");
        }
    }

    #[test]
    fn keeps_whoami_at_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();
        let caller = &environment.vpn_server;

        let address = caller.request(&format!("http://{PUBLIC_ADDRESS}/whoami"), FORGED_HEADER);

        assert_eq!(address, caller.address);
    }

    #[test]
    fn keeps_certificate_of_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();

        // `openssl` gets the certificate of the address because it doesn't send a server name
        let connection = environment.connect_public(&format!(
            "-noservername -verify_ip {PUBLIC_ADDRESS} -verify_return_error"
        ));

        assert!(
            connection.stdout.contains("Verify return code: 0 (ok)"),
            "{}",
            connection.stdout
        );
        assert_eq!(
            read_certificate(&environment, "-checkend 604800").trim_end(),
            "Certificate will expire"
        );
    }

    #[test]
    fn is_only_name_with_certificate() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();

        // `pebble` resolves in the test, so a certificate for it wouldn't fail because of DNS
        for host in ["pebble", "other.example.com"] {
            let response = environment.request_public(&format!(
                "--insecure -w '%{{size_download}}' --connect-to ::{PUBLIC_ADDRESS}:443 \
                 https://{host}/"
            ));
            assert_eq!(response.stdout, "0", "{host}: {}", response.stderr);
        }

        let certificates = environment.run_ok(
            "find $(podman volume inspect --format '{{.Mountpoint}}' jacktv-caddy) \
                 -name '*.crt' -printf '%f\n' | sort",
        );
        assert_eq!(certificates, format!("{PUBLIC_ADDRESS}.crt\n{DOMAIN}.crt"));
    }
}

mod removed_domain {
    use super::*;

    #[test]
    fn opens_setup_page_at_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page_on_domain();

        environment
            .run_ok("sed -i /JACKTV_DOMAIN/d /etc/jacktv/env && systemctl restart jacktv-caddy");
        environment.wait_for_public_page();

        let page = environment.request_public(&format!("https://{PUBLIC_ADDRESS}/"));
        assert!(page.stdout.contains("<title>"), "{}", page.stdout);
    }
}

mod empty_domain {
    use super::*;

    #[test]
    fn opens_setup_page_at_address() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page(PUBLIC_ADDRESS);
        environment.add_domain_to_hosts();
        environment.add_to_env_file("JACKTV_DOMAIN=");
        environment.run_ok("systemctl start jacktv jacktv-caddy");
        environment.wait_for_public_page();

        let page = environment.request_public(&format!("https://{PUBLIC_ADDRESS}/"));
        assert!(page.stdout.contains("<title>"), "{}", page.stdout);

        // curl returns 35 for a failed TLS handshake
        let other_host = environment.request_public(&format!("--insecure https://{DOMAIN}/"));
        assert_eq!(other_host.status, 35, "{}", other_host.stdout);
    }
}

mod wrong_domain {
    use super::*;

    #[test]
    fn serves_no_page() {
        const ERROR: &str = "JACKTV_DOMAIN isn't a lowercase domain like jacktv.example.com";

        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page(PUBLIC_ADDRESS);

        for (tries, domain) in [
            "https://jacktv.example.com",
            "*.example.com",
            "Jacktv.example.com",
            "jacktv.example.com pebble",
            "\"jacktv.example.com\npebble.example.com\"",
            "203.0.113.5",
            "pebble",
        ]
        .into_iter()
        .enumerate()
        {
            environment.run_ok(&format!(
                "cat > /etc/jacktv/env <<'EOF'
JACKTV_PUBLIC_IP={PUBLIC_ADDRESS}
JACKTV_DOMAIN={domain}
EOF"
            ));

            let start = environment.run("systemctl start jacktv-caddy");
            let sockets = environment.run_ok("ss -Hlntu 'sport = :80 or sport = :443'");
            environment.run_ok("systemctl stop jacktv-caddy; systemctl reset-failed");

            assert_ne!(start.status, 0, "{domain}");
            assert_eq!(sockets, "", "{domain}");
            wait_until("the log has the error", Duration::from_secs(10), || {
                read_caddy_log(&environment).matches(ERROR).count() > tries
            });
        }
    }
}

mod crash {
    use super::*;

    #[test]
    fn restarts_units() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        for unit in ["jacktv", "jacktv-caddy"] {
            environment.run_ok(&format!(
                "kill -KILL $(systemctl show --property MainPID --value {unit})"
            ));
            wait_until(&format!("{unit} restarts"), Duration::from_secs(30), || {
                read_unit_number(&environment, unit, "NRestarts") == 1
            });
            environment.wait_for_public_page();
        }
    }
}

mod stopped_program {
    use super::*;

    #[test]
    fn keeps_requests_out_of_log() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();
        environment.run_ok("systemctl stop jacktv");

        let response = environment.request_public(&format!(
            "-w '%{{http_code}}' https://{PUBLIC_ADDRESS}/api/me"
        ));
        assert_eq!(response.stdout, "502", "{}", response.stderr);

        let log = stop_caddy(&environment);
        assert!(!log.contains("/api/me"), "{log}");
    }
}

mod open_ports {
    use super::*;

    #[test]
    fn are_80_and_443_on_ipv4() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_public_page();

        let sockets = environment.run_ok("ss -Hlntu | awk '{ print $1, $5 }' | sort");

        assert_eq!(
            sockets.lines().collect::<Vec<_>>(),
            // Caddy also listens on 127.0.0.1, the first address of `default_bind`
            [
                "tcp 0.0.0.0:443",
                "tcp 0.0.0.0:80",
                "tcp 127.0.0.1:443",
                "tcp 127.0.0.1:80",
                // HTTP/3
                "udp 0.0.0.0:443",
                "udp 127.0.0.1:443",
            ]
        );
    }
}

mod reboot {
    use super::*;

    #[test]
    fn serves_page_with_same_certificate_and_starts_apps() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_public_page();
        program.save_vpn_file(&environment.vpn_server.client_config());
        assert_eq!(wait_for_result(&program)["status"], "finished");
        let serial = read_certificate(&environment, "-serial");
        assert!(serial.starts_with("serial="), "{serial}");

        environment.reboot();

        environment.wait_for_public_page();
        assert_eq!(read_certificate(&environment, "-serial"), serial);
        let caddy_ready = read_unit_number(
            &environment,
            "jacktv-caddy",
            "ActiveEnterTimestampMonotonic",
        );
        let program_start =
            read_unit_number(&environment, "jacktv", "InactiveExitTimestampMonotonic");
        assert!(
            caddy_ready < program_start,
            "jacktv started at {program_start} before Caddy was ready at {caddy_ready}"
        );

        wait_for_status(&program, "finished");
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
    }
}

mod taken_port {
    use super::*;

    #[test]
    fn serves_page_once_port_is_free() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page(PUBLIC_ADDRESS);
        environment.run_ok(
            "systemd-run --unit port-80 systemd-socket-activate --listen 0.0.0.0:80 /bin/true",
        );
        environment.run("systemctl start jacktv jacktv-caddy");

        wait_until("Caddy restarts", Duration::from_secs(30), || {
            read_unit_number(&environment, "jacktv-caddy", "NRestarts") >= 1
        });
        let log = read_caddy_log(&environment);
        assert!(log.contains("address already in use"), "{log}");
        environment.run_ok("systemctl stop port-80");

        environment.wait_for_public_page();
    }
}

mod missing_address {
    use super::*;

    #[test]
    fn serves_no_page() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page(PUBLIC_ADDRESS);
        environment.run_ok("echo > /etc/jacktv/env");

        assert_caddy_fails(&environment);
    }
}

mod host_name {
    use super::*;

    #[test]
    fn serves_no_page() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page("pebble");

        assert_caddy_fails(&environment);
    }
}

mod wrong_address {
    use super::*;

    #[test]
    fn serves_no_page() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _pebble = environment.prepare_public_page("203.0.113.9");

        environment.run_ok("systemctl start jacktv jacktv-caddy");

        let mut page = String::new();
        wait_until("Caddy answers", Duration::from_secs(60), || {
            let response = environment.request_public(&format!("http://{PUBLIC_ADDRESS}/"));
            page = response.stdout;
            response.status == 0
        });
        assert_eq!(page, "");

        // curl returns 35 for a failed TLS handshake
        let response = environment.request_public(&format!("https://{PUBLIC_ADDRESS}/"));
        assert_eq!(response.status, 35, "{}", response.stderr);
    }
}

mod vpn_file {
    use super::*;

    #[test]
    fn finishes_setup() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_public_page();

        program.save_vpn_file(&environment.vpn_server.client_config());

        let status = wait_for_result(&program);
        assert_eq!(status["status"], "finished", "{status}");
        assert_eq!(status["vpn_address"], EXIT_ADDRESS);
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod missing_polkit_rule {
    use super::*;

    #[test]
    fn reports_podman_version() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.run_ok("rm /etc/polkit-1/rules.d/50-jacktv.rules; systemctl restart polkit");
        let program = environment.start_public_page();

        program.save_vpn_file(&environment.vpn_server.client_config());

        assert_eq!(wait_for_result(&program)["status"], "failed");
        let report = program.report();
        assert!(report.contains("Podman: 5."), "{report}");
    }
}
