use std::time::Duration;

use deployment::{
    EXIT_ADDRESS, Environment, JACKUI_URL, PROGRAM_SOCKET, PROGRAM_URL, Program, wait_until,
};
use serde_json::{Value, json};

use super::IMAGE;

const SERVER_NAME: &str = "vpn.example.com";
pub(super) const APP_UNITS: [&str; 3] = ["jacktv-jackett", "jacktv-postgres", "jacktv-jackui"];

fn read_status(program: &Program) -> Value {
    serde_json::from_str(&program.vpn_status()).unwrap()
}

pub(super) fn wait_for_result(program: &Program) -> Value {
    let mut status = Value::Null;
    wait_until("the run ends", Duration::from_secs(480), || {
        status = read_status(program);
        status["status"] != "running"
    });

    status
}

pub(super) fn wait_for_status(program: &Program, expected: &str) -> Value {
    let mut status = Value::Null;
    wait_until(expected, Duration::from_secs(200), || {
        status = read_status(program);
        status["status"] == expected
    });

    status
}

fn assert_no_secrets(environment: &Environment, file: &str, log: &str) {
    let private_key = file
        .lines()
        .find_map(|line| line.strip_prefix("PrivateKey = "))
        .unwrap();

    for secret in [
        &environment.control_key,
        &environment.jackett_api_key,
        private_key,
    ] {
        assert!(!log.contains(secret));
    }
}

mod other_user {
    use super::*;

    #[test]
    fn cannot_connect() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_program();

        let response = environment.run_as(
            "nobody",
            &format!("curl -sS --unix-socket {PROGRAM_SOCKET} {PROGRAM_URL}"),
        );

        // expects 7 because curl returns it for a failed connection
        assert_eq!(response.status, 7, "{}", response.stdout);
    }
}

mod apps {
    use super::*;

    #[test]
    fn cannot_see_socket() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_program();
        program.save_vpn_file(&environment.vpn_server.client_config());
        assert_eq!(wait_for_result(&program)["status"], "finished");

        for container in APP_UNITS.into_iter().chain(["jacktv-vpn"]) {
            let root = format!("/proc/{}/root", environment.main_process(container));

            environment.run_ok(&format!(
                "test -d {root}/run && ! test -e {root}{PROGRAM_SOCKET}"
            ));
        }
    }
}

mod second_program {
    use super::*;

    #[test]
    fn replaces_socket() {
        let environment = Environment::boot_with_program(&IMAGE);
        let _program = environment.start_program();
        let read_socket = || environment.run(&format!("stat -c %i:%Z {PROGRAM_SOCKET}"));
        let first_socket = read_socket().stdout;

        environment.run_program_as_unit("jacktv-second");
        wait_until("the socket is new", Duration::from_secs(30), || {
            let socket = read_socket();
            socket.status == 0 && socket.stdout != first_socket
        });
        environment.run_ok("systemctl stop jacktv");

        environment.run_ok(&format!(
            "curl -fsS --retry 5 --retry-all-errors --unix-socket {PROGRAM_SOCKET} -o /dev/null \
             {PROGRAM_URL}"
        ));
    }
}

mod vpn_file {
    use super::*;

    #[test]
    fn finishes_setup() {
        let environment = Environment::boot_with_program(&IMAGE);
        let address = &environment.vpn_server.address;
        environment.run_ok(&format!("echo '{address} {SERVER_NAME}' >> /etc/hosts"));
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();

        // saves it again because the VPN and the apps already run then
        for _ in 0..2 {
            program.save_vpn_file(&file.replace(address, SERVER_NAME));

            let status = wait_for_result(&program);
            assert_eq!(status["status"], "finished", "{status}");
            assert_eq!(status["server"], SERVER_NAME);
            assert_eq!(status["vpn_address"], EXIT_ADDRESS);
        }
        assert_eq!(environment.unit_state("jacktv-vpn"), "active");
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
        environment.run_ok(&format!("curl -fsS {JACKUI_URL}/healthz"));
        assert!(environment.jackett_accepts_key(&environment.jackett_api_key));
        assert_eq!(environment.leaked_packets(), 0);

        assert_no_secrets(&environment, &file, &environment.program_log());
    }
}

mod new_file_while_apps_start {
    use super::*;

    #[test]
    fn finishes_setup() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();
        // creates the database first because Postgres can't use one that is only half created
        program.save_vpn_file(&file);
        assert_eq!(wait_for_result(&program)["status"], "finished");

        program.save_vpn_file(&file);
        wait_until("Postgres starts", Duration::from_secs(240), || {
            environment.unit_state("jacktv-postgres") == "activating"
        });

        program.save_vpn_file(&file);
        assert_eq!(read_status(&program)["steps"][0]["state"], "running");

        let status = wait_for_result(&program);
        assert_eq!(status["status"], "finished", "{status}");
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod vpn_gone_before_app_start {
    use super::*;

    // stops the VPN right before `jacktv` starts Postgres for the first time
    const SYSTEMCTL: &str = r#"case "$*" in
*start*jacktv-postgres*) mkdir /tmp/stopped 2> /dev/null && /usr/bin/systemctl stop jacktv-vpn ;;
esac
exec /usr/bin/systemctl "$@"
"#;

    #[test]
    fn starts_no_app_until_next_test() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.replace_command("systemctl", SYSTEMCTL);
        let program = environment.start_program();

        program.save_vpn_file(&environment.vpn_server.client_config());

        let status = wait_for_result(&program);
        assert_eq!(status["reason"], "app_not_started", "{status}");
        assert_eq!(status["steps"][4]["action"], "start_postgres");
        assert_eq!(
            status["cause"],
            json!({ "type": "not_running", "unit": "jacktv-vpn" })
        );
        assert_eq!(environment.containers(), Vec::<String>::new());

        program.start_apps();
        assert_eq!(wait_for_result(&program)["status"], "finished");
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod vpn_gone_before_health_check {
    use super::*;

    // stops the VPN right after `jacktv` has started JackUI
    const SYSTEMCTL: &str = r#"/usr/bin/systemctl "$@" || exit
case "$*" in
*start*jacktv-jackui*) /usr/bin/systemctl stop jacktv-vpn ;;
esac
"#;

    #[test]
    fn stops_apps() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.replace_command("systemctl", SYSTEMCTL);
        let program = environment.start_program();

        program.save_vpn_file(&environment.vpn_server.client_config());

        let status = wait_for_result(&program);
        assert_eq!(status["reason"], "app_not_started", "{status}");
        assert_eq!(status["steps"][4]["action"], "request_health");
        assert_eq!(environment.containers(), Vec::<String>::new());
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod vpn_gone_after_setup {
    use super::*;

    #[test]
    fn stops_apps_until_vpn_works() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_program();
        program.save_vpn_file(&environment.vpn_server.client_config());
        assert_eq!(wait_for_result(&program)["status"], "finished");

        environment.vpn_server.stop_wireguard();
        let status = wait_for_status(&program, "failed");
        assert_eq!(status["reason"], "no_connection", "{status}");
        assert_eq!(status["steps"][1]["state"], "failed");
        assert!(status["next_try_seconds"].is_u64(), "{status}");
        assert_eq!(environment.containers(), Vec::<String>::new());

        environment.vpn_server.start_wireguard();
        wait_for_status(&program, "finished");
        for unit in APP_UNITS {
            assert_eq!(environment.unit_state(unit), "active", "{unit}");
        }
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod killed_app {
    use super::*;

    fn show_invocation(unit: &str) -> String {
        format!("systemctl show --property=InvocationID --value {unit}")
    }

    #[test]
    fn runs_again() {
        let environment = Environment::boot_with_program(&IMAGE);
        let program = environment.start_program();
        program.save_vpn_file(&environment.vpn_server.client_config());
        assert_eq!(wait_for_result(&program)["status"], "finished");
        let vpn_process = environment.main_process("jacktv-vpn");

        for container in ["jacktv-jackett", "jacktv-jackui"] {
            // compares the ID of the run because the unit can be off for less than a second
            let invocation = environment.run_ok(&show_invocation(container));
            let process = environment.main_process(container);
            environment.run_ok(&format!("kill -KILL {process}"));

            wait_until("the app runs again", Duration::from_secs(120), || {
                environment.run_ok(&show_invocation(container)) != invocation
                    && environment.unit_state(container) == "active"
            });
            assert_eq!(read_status(&program)["status"], "finished");
        }

        environment.run_ok(&format!(
            "curl -fsS --retry 60 --retry-delay 1 --retry-all-errors {JACKUI_URL}/healthz"
        ));
        assert_eq!(environment.main_process("jacktv-vpn"), vpn_process);
        assert_eq!(environment.leaked_packets(), 0);
    }
}

mod vpn_never_healthy {
    use super::*;

    #[test]
    fn reports_time_limit() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.vpn_server.stop_wireguard();
        environment.run_ok(
            "mkdir -p /run/systemd/system/jacktv-vpn.service.d
             printf '[Service]\nTimeoutStartSec=20\n' \
                 > /run/systemd/system/jacktv-vpn.service.d/timeout.conf
             systemctl daemon-reload",
        );
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();

        program.save_vpn_file(&file);

        let status = wait_for_result(&program);
        assert_eq!(
            status["cause"],
            json!({ "type": "start_timeout", "unit": "jacktv-vpn", "seconds": 20 })
        );
        let report = program.report();
        assert!(report.contains("Podman: 5."), "{report}");
        assert!(report.contains("] Connecting to <VPN server>:"), "{report}");
        assert_no_secrets(&environment, &file, &report);
        assert!(
            !report.contains(&environment.vpn_server.address),
            "{report}"
        );
        assert!(!report.contains(&environment.address()), "{report}");
    }
}

mod jackui_exits {
    use super::*;

    #[test]
    fn reports_exit_code() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.run_ok("sed -i '/JACKUI_JWT_SECRET/d' /var/lib/jacktv/jackui.env");
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();

        program.save_vpn_file(&file);

        let status = wait_for_result(&program);
        assert_eq!(status["steps"][4]["action"], "request_health");
        assert_eq!(
            status["cause"],
            json!({ "type": "exit_code", "unit": "jacktv-jackui", "code": 1 })
        );
        let report = program.report();
        assert!(
            report.contains("jwt_secret missing or too short"),
            "{report}"
        );
        assert_no_secrets(&environment, &file, &report);
        assert!(!report.contains(&environment.admin_password), "{report}");
    }
}

mod missing_polkit_rule {
    use super::*;

    #[test]
    fn reports_refused_command() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.run_ok("rm /etc/polkit-1/rules.d/50-jacktv.rules; systemctl restart polkit");
        let program = environment.start_program();

        program.save_vpn_file(&environment.vpn_server.client_config());

        let status = wait_for_result(&program);
        assert_eq!(status["steps"][0]["action"], "stop_unit");
        assert_eq!(status["cause"], json!({ "type": "not_allowed" }));
    }
}

mod broken_vpn_env {
    use super::*;

    #[test]
    fn keeps_secrets_out_of_log() {
        let environment = Environment::boot_with_program(&IMAGE);
        environment.run_ok(&format!(
            "echo 'HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={}' > /var/lib/jacktv/vpn.env",
            environment.control_key
        ));
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();

        program.save_vpn_file(&file);

        let status = wait_for_result(&program);
        assert_eq!(status["reason"], "internal");
        let mut log = String::new();
        wait_until("jacktv logs the error", Duration::from_secs(10), || {
            log = environment.program_log();
            log.contains("internal error")
        });
        assert_no_secrets(&environment, &file, &log);
    }
}
