use deployment::Environment;

use super::IMAGE;

const UNITS: [(&str, &str); 4] = [
    ("jacktv-vpn", "Shutdown successful"),
    ("jacktv-postgres", "database system is shut down"),
    ("jacktv-jackett", "Jackett"),
    ("jacktv-jackui", "JackUI"),
];

fn read_log(environment: &Environment, unit: &str) -> String {
    environment.run_ok(&format!("runuser -u jacktv -- cat /run/jacktv/{unit}.log"))
}

mod stopped_units {
    use super::*;

    #[test]
    fn write_log_of_last_run() {
        let environment = Environment::boot(&IMAGE);
        environment.add_jacktv_user();
        environment.start_apps();
        environment.run_ok("systemctl stop jacktv-vpn");

        for (unit, message) in UNITS {
            let log = read_log(&environment, unit);
            assert!(log.contains(message), "{unit}: {log}");
            assert!(log.lines().count() <= 100, "{unit}");

            let other_user = environment.run_as("nobody", &format!("cat /run/jacktv/{unit}.log"));
            assert_ne!(other_user.status, 0, "{unit}");
        }

        // a second run replaces the log
        environment.run_ok("systemctl start jacktv-vpn; podman kill jacktv-vpn");
        deployment::wait_until("the VPN stops", std::time::Duration::from_secs(30), || {
            environment.unit_state("jacktv-vpn") == "failed"
        });
        assert!(!read_log(&environment, "jacktv-vpn").contains("Shutdown successful"));
    }
}

mod missing_image {
    use super::*;

    #[test]
    fn is_in_log() {
        let environment = Environment::boot(&IMAGE);
        environment.add_jacktv_user();
        environment.run_ok(
            "sed -i 's|^Image=.*|Image=localhost/missing:1|' \
                 /etc/containers/systemd/jacktv-vpn.container
             systemctl daemon-reload",
        );

        assert_ne!(environment.run("systemctl start jacktv-vpn").status, 0);

        assert!(read_log(&environment, "jacktv-vpn").contains("localhost/missing:1"));
    }
}
