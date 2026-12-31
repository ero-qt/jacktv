use deployment::Environment;

use super::IMAGE;

const KEY_FILE: &str = "/var/lib/jacktv/jackett_api_key.txt";

fn start_jackett(environment: &Environment) {
    environment.run_ok("systemctl start jacktv-jackett");
}

mod new_volume {
    use super::*;

    #[test]
    fn accepts_key_from_file() {
        let environment = Environment::boot(&IMAGE);

        start_jackett(&environment);

        assert!(environment.jackett_accepts_key(&environment.jackett_api_key));
        assert!(!environment.jackett_accepts_key("other"));
        let other_user = environment.run_as("nobody", &format!("cat {KEY_FILE}"));
        assert_ne!(other_user.status, 0);
    }
}

mod older_config {
    use super::*;

    #[test]
    fn keeps_old_key() {
        let environment = Environment::boot(&IMAGE);
        start_jackett(&environment);
        environment.run_ok(&format!(
            "systemctl stop jacktv-vpn
             printf new > {KEY_FILE}"
        ));

        start_jackett(&environment);
        assert!(environment.jackett_accepts_key(&environment.jackett_api_key));
        assert!(!environment.jackett_accepts_key("new"));

        environment.run_ok(
            "systemctl stop jacktv-vpn
             podman volume rm jacktv-jackett",
        );
        start_jackett(&environment);
        assert!(environment.jackett_accepts_key("new"));
    }
}

mod key_with_line_break {
    use super::*;

    #[test]
    fn is_rejected() {
        let environment = Environment::boot(&IMAGE);
        environment.run_ok(&format!("echo >> {KEY_FILE}"));

        start_jackett(&environment);

        assert!(!environment.jackett_accepts_key(&environment.jackett_api_key));
    }
}

mod missing_file {
    use super::*;

    // Jackett would otherwise create a key that JackUI doesn't have
    #[test]
    fn keeps_jackett_off() {
        let environment = Environment::boot(&IMAGE);
        environment.run_ok(&format!("rm {KEY_FILE}"));

        let start = environment.run("systemctl start jacktv-jackett");

        assert_ne!(start.status, 0);
        assert_eq!(environment.unit_state("jacktv-jackett"), "failed");
        assert_ne!(environment.run(&format!("test -e {KEY_FILE}")).status, 0);
    }
}
