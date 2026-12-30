use std::time::Duration;

use deployment::{EXIT_ADDRESS, Environment, Program, wait_until};
use serde_json::Value;

use super::IMAGE;

const SERVER_NAME: &str = "vpn.example.com";

fn wait_for_result(program: &Program) -> Value {
    let mut status = Value::Null;
    wait_until("the VPN test ends", Duration::from_secs(240), || {
        status = serde_json::from_str(&program.vpn_status()).unwrap();
        status["status"] != "running"
    });

    status
}

fn assert_no_secrets(environment: &Environment, file: &str, log: &str) {
    let private_key = file
        .lines()
        .find_map(|line| line.strip_prefix("PrivateKey = "))
        .unwrap();

    for secret in [&environment.control_key, private_key] {
        assert!(!log.contains(secret));
    }
}

mod vpn_file {
    use super::*;

    #[test]
    fn connects_vpn() {
        let environment = Environment::boot_with_program(&IMAGE);
        let address = &environment.vpn_server.address;
        environment.run_ok(&format!("echo '{address} {SERVER_NAME}' >> /etc/hosts"));
        let program = environment.start_program();
        let file = environment.vpn_server.client_config();

        // saves it again because the VPN already runs then
        for _ in 0..2 {
            program.save_vpn_file(&file.replace(address, SERVER_NAME));

            let status = wait_for_result(&program);
            assert_eq!(status["status"], "connected");
            assert_eq!(status["server"], SERVER_NAME);
            assert_eq!(status["vpn_address"], EXIT_ADDRESS);
        }
        assert_eq!(environment.unit_state("jacktv-vpn"), "active");
        assert_eq!(environment.unit_state("jacktv-jackett"), "inactive");
        assert_eq!(environment.leaked_packets(), 0);

        assert_no_secrets(&environment, &file, &environment.program_log());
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
