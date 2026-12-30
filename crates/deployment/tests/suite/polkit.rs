use deployment::Environment;

use super::IMAGE;

/// Finds the part of the error that systemd 257 on Debian 13 and 259 on Ubuntu 26.04 share.
fn is_denied(stderr: &str) -> bool {
    stderr.to_lowercase().contains("interactive authentication")
}

mod jacktv_user {
    use super::*;

    #[test]
    fn controls_units() {
        let environment = Environment::boot(&IMAGE);
        environment.add_jacktv_user();

        for unit in [
            "jacktv-vpn",
            "jacktv-postgres",
            "jacktv-jackett",
            "jacktv-jackui",
        ] {
            for verb in ["start", "stop"] {
                let output = environment.run_as("jacktv", &format!("systemctl {verb} {unit}"));

                assert_eq!(output.status, 0, "{verb} {unit}: {}", output.stderr);
            }
        }
    }
}

mod other_action {
    use super::*;

    #[test]
    fn fails() {
        let environment = Environment::boot(&IMAGE);
        environment.add_jacktv_user();

        for (user, command) in [
            ("jacktv", "start jacktv-pod"),
            ("jacktv", "start jacktv-network"),
            ("jacktv", "stop dbus.socket"),
            ("jacktv", "start jacktv-vpn jacktv-pod"),
            ("jacktv", "kill jacktv-vpn"),
            ("jacktv", "restart jacktv-vpn"),
            ("jacktv", "try-restart jacktv-vpn"),
            ("jacktv", "reload-or-restart jacktv-vpn"),
            ("jacktv", "daemon-reload"),
            ("jacktv", "enable podman.socket"),
            ("jacktv", "mask --runtime jacktv-vpn"),
            ("jacktv", "set-property --runtime jacktv-vpn CPUWeight=1"),
            ("jacktv", "start jacktv-vpn@1"),
            ("jacktv", "start jacktv-vpn.socket"),
            ("nobody", "start jacktv-vpn"),
        ] {
            let output = environment.run_as(user, &format!("systemctl {command}"));

            assert_ne!(output.status, 0, "{user}: {command}");
            assert!(
                is_denied(&output.stderr),
                "{user}: {command}: {}",
                output.stderr
            );
        }
    }
}

mod new_unit_with_allowed_name {
    use super::*;

    // removes the unit file because systemd returns another error for the name of an existing unit
    #[test]
    fn fails() {
        let environment = Environment::boot(&IMAGE);
        environment.add_jacktv_user();

        environment.run_ok(
            "rm /etc/containers/systemd/jacktv-vpn.container
             systemctl daemon-reload",
        );
        let output = environment.run_as(
            "jacktv",
            "systemd-run --no-ask-password --unit jacktv-vpn touch /root/created",
        );

        assert_ne!(output.status, 0);
        assert!(is_denied(&output.stderr), "{}", output.stderr);
        assert_ne!(environment.run("test -e /root/created").status, 0);
    }
}
