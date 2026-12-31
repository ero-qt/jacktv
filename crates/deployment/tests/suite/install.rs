use std::time::Duration;

use deployment::{Environment, JACKUI_URL, wait_until};

use super::IMAGE;

const DATA_DIR: &str = "/var/lib/jacktv";

mod fresh_server {
    use super::*;

    #[test]
    fn creates_settings() {
        let environment = Environment::boot_before_install(&IMAGE);
        // creates the WireGuard file as root because an admin can add it before the first run
        environment.run_ok(&format!(
            "install -d -m 700 {DATA_DIR} {DATA_DIR}/wireguard
             cat > {DATA_DIR}/wireguard/wg0.conf <<'EOF'\n{}\nEOF",
            environment.vpn_server.client_config()
        ));

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert_eq!(
            environment.run_ok(&format!(
                "cd {DATA_DIR} && find . -printf '%p %u:%g %m\n' | sort"
            )),
            ". jacktv:jacktv 700\n\
             ./jackett_api_key.txt jacktv:jacktv 644\n\
             ./jackui.env jacktv:jacktv 600\n\
             ./postgres.env jacktv:jacktv 600\n\
             ./vpn.env jacktv:jacktv 600\n\
             ./wireguard jacktv:jacktv 700\n\
             ./wireguard/wg0.conf jacktv:jacktv 600"
        );

        let read_checksums =
            || environment.run_ok(&format!("cd {DATA_DIR} && sha256sum *.env *.txt */*"));
        let checksums = read_checksums();
        assert_eq!(environment.run_install_as("root").status, 0);
        assert_eq!(read_checksums(), checksums);

        environment.run_ok("systemctl start jacktv-jackett jacktv-jackui");
        wait_until("JackUI is healthy", Duration::from_secs(120), || {
            let health = environment.run(&format!("curl -fsS {JACKUI_URL}/healthz"));
            health.status == 0
        });
        let key = environment.run_ok(&format!(
            "sed -n s/^JACKETT_API_KEY=//p {DATA_DIR}/jackui.env"
        ));
        assert!(environment.jackett_accepts_key(&key));
    }
}

mod planted_file {
    use super::*;

    #[test]
    fn keeps_target() {
        const TARGET: &str = "/var/lib/outside";

        let environment = Environment::boot_before_install(&IMAGE);
        assert_eq!(environment.run_install_as("root").status, 0);
        // has mode 666 because Linux only lets users create hard links to files they can write
        environment.run_ok(&format!("echo TZ=outside > {TARGET} && chmod 666 {TARGET}"));
        let read_target =
            || environment.run_ok(&format!("stat -c '%U:%G %a' {TARGET} && cat {TARGET}"));

        for (link_command, cause) in [
            ("ln -s", "it's a symlink"),
            ("ln", "the file has more than 1 hard link"),
        ] {
            let link = format!("{DATA_DIR}/vpn.env");
            for command in [
                format!("rm {link}"),
                format!("{link_command} {TARGET} {link}"),
            ] {
                let planted = environment.run_as("jacktv", &command);
                assert_eq!(planted.status, 0, "{}", planted.stderr);
            }

            let install = environment.run_install_as("root");

            assert_eq!(read_target(), "root:root 666\nTZ=outside");
            assert_eq!(install.status, 1);
            assert_eq!(
                install.stderr,
                format!("error: can't open '{link}': {cause}\n")
            );
        }
    }
}

mod without_root {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = Environment::boot_before_install(&IMAGE);

        let install = environment.run_install_as("nobody");

        assert_eq!(install.status, 1);
        assert_eq!(install.stdout, "");
        assert_eq!(
            install.stderr,
            "error: 'jacktv install' needs root, run it with 'sudo'\n"
        );
        environment.run_ok(&format!(
            "! test -e {DATA_DIR} && ! getent passwd jacktv > /dev/null"
        ));
    }
}
