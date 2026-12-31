use std::time::Duration;

use deployment::{Environment, JACKUI_URL, wait_until};

use super::IMAGE;

const DATA_DIR: &str = "/var/lib/jacktv";
const ENV_FILE: &str = "/etc/jacktv/env";

fn boot_with_public_address() -> Environment {
    let environment = Environment::boot_before_install(&IMAGE);
    environment.run_ok(
        "ip address add 203.0.113.9/32 dev lo
         ip route replace default $(ip route show default | cut -d ' ' -f 2-5) src 203.0.113.9",
    );

    environment
}

fn assert_nothing_created(environment: &Environment) {
    environment.run_ok(&format!(
        "! test -e {DATA_DIR} && ! test -e /etc/jacktv && ! getent passwd jacktv > /dev/null"
    ));
}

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

mod private_address {
    use super::*;

    #[test]
    fn asks_in_terminal() {
        let environment = Environment::boot_before_install(&IMAGE);

        let install = environment.run_install_in_terminal("203.0.113.5\\r\\r");

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Public IPv4 address of this server"),
            "{}",
            install.stdout
        );
        assert!(!install.stdout.contains("Subdomain"), "{}", install.stdout);
        assert_eq!(
            environment.run_ok(&format!("stat -c '%U:%G %a' {ENV_FILE} && cat {ENV_FILE}")),
            "root:root 644\nJACKTV_PUBLIC_IP=203.0.113.5"
        );
    }

    #[test]
    fn needs_terminal_or_option() {
        let environment = Environment::boot_before_install(&IMAGE);

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 1);
        assert_eq!(install.stdout, "");
        assert_eq!(
            install.stderr,
            "error: can't ask for the server's public IPv4 address without a terminal, add \
             '--public-ip <ADDRESS>'\n"
        );
        assert_nothing_created(&environment);
    }
}

mod domain {
    use super::*;

    const OPTIONS: &str = "--public-ip 203.0.113.5 --domain watch.example.com";
    const ADD_RECORD: &str = "echo 203.0.113.5 watch.example.com >> /etc/hosts";
    const SAVED: &str = "JACKTV_PUBLIC_IP=203.0.113.5\nJACKTV_DOMAIN=watch.example.com";

    fn boot_without_dns() -> Environment {
        let environment = Environment::boot_before_install(&IMAGE);
        // only looks up names in `/etc/hosts` because the tests don't send DNS queries
        environment.run_ok("sed -i 's/^hosts:.*/hosts: files/' /etc/nsswitch.conf");

        environment
    }

    #[test]
    fn is_asked_in_terminal() {
        let environment = boot_without_dns();
        environment.run_ok(ADD_RECORD);

        let install = environment.run_install_in_terminal("203.0.113.5\\rexample.com\\r\\r");

        assert_eq!(install.status, 0, "{}", install.stdout);
        for text in [
            "Domain (optional): example.com",
            "Subdomain [watch]: ",
            "https://watch.example.com",
        ] {
            assert!(install.stdout.contains(text), "{}", install.stdout);
        }
        assert_eq!(environment.run_ok(&format!("cat {ENV_FILE}")), SAVED);
    }

    #[test]
    fn is_asked_without_usable_address() {
        let environment = boot_without_dns();
        environment.run_ok(&format!("{ADD_RECORD} && mkdir /etc/jacktv"));

        for address in ["", "wrong"] {
            environment.run_ok(&format!("echo JACKTV_PUBLIC_IP={address} > {ENV_FILE}"));

            let install = environment.run_install_in_terminal("203.0.113.5\\rexample.com\\r\\r");

            assert_eq!(install.status, 0, "{}", install.stdout);
            assert_eq!(environment.run_ok(&format!("cat {ENV_FILE}")), SAVED);
        }
    }

    #[test]
    fn is_kept_from_option() {
        let environment = boot_without_dns();
        environment.run_ok(ADD_RECORD);

        for options in [OPTIONS, ""] {
            let install = environment.run_install_without_terminal(options);

            assert_eq!(install.status, 0, "{}", install.stderr);
            assert_eq!(environment.run_ok(&format!("cat {ENV_FILE}")), SAVED);
        }
    }

    #[test]
    fn is_only_asked_on_first_run() {
        let environment = boot_without_dns();
        let install = environment.run_install_without_terminal("--public-ip 203.0.113.5");
        assert_eq!(install.status, 0, "{}", install.stderr);

        let install = environment.run_install_without_answers("--public-ip 203.0.113.5");

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert!(!install.stdout.contains("Domain"), "{}", install.stdout);
    }

    #[test]
    fn has_to_resolve_to_new_address() {
        let environment = boot_without_dns();
        environment.run_ok(ADD_RECORD);
        let install = environment.run_install_without_terminal(OPTIONS);
        assert_eq!(install.status, 0, "{}", install.stderr);

        let install = environment.run_install_without_terminal("--public-ip 203.0.113.6");

        assert_eq!(install.status, 1);
        assert!(
            install
                .stderr
                .contains("watch.example.com resolves to:\n\n  203.0.113.5\n"),
            "{}",
            install.stderr
        );
        assert_eq!(environment.run_ok(&format!("cat {ENV_FILE}")), SAVED);
    }

    #[test]
    fn needs_record_without_terminal() {
        let environment = boot_without_dns();

        let install = environment.run_install_without_terminal(OPTIONS);

        assert_eq!(install.status, 1);
        assert!(
            install
                .stderr
                .contains("A      watch.example.com   203.0.113.5"),
            "{}",
            install.stderr
        );
        assert_nothing_created(&environment);
    }

    #[test]
    fn is_saved_after_record_appears() {
        let environment = boot_without_dns();

        let install = environment.run_install_while_waiting(OPTIONS, ADD_RECORD);

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert_eq!(environment.run_ok(&format!("cat {ENV_FILE}")), SAVED);
    }

    #[test]
    fn changes_nothing_after_ctrl_c() {
        let environment = boot_without_dns();

        let install = environment.run_install_while_waiting(OPTIONS, "printf '\\003'");

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .ends_with("Canceled. Nothing was changed.\r\n"),
            "{}",
            install.stdout
        );
        assert_nothing_created(&environment);
    }
}

mod wrong_answer {
    use super::*;

    #[test]
    fn asks_until_correct() {
        let environment = Environment::boot_before_install(&IMAGE);
        let backspaces = "\\177".repeat("10.0.0.5".len());

        let install = environment
            .run_install_in_terminal(&format!("\\r10.0.0.5\\r{backspaces}203.0.113.5\\r\\r"));

        assert_eq!(install.status, 0, "{}", install.stdout);
        for error in ["Enter an address", "'10.0.0.5' isn't a public address"] {
            assert!(install.stdout.contains(error), "{}", install.stdout);
        }
        assert_eq!(
            environment.run_ok(&format!("cat {ENV_FILE}")),
            "JACKTV_PUBLIC_IP=203.0.113.5"
        );
    }
}

mod public_address {
    use super::*;

    #[test]
    fn is_used() {
        let environment = boot_with_public_address();

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert!(install.stdout.contains("203.0.113.9"), "{}", install.stdout);
        assert_eq!(
            environment.run_ok(&format!("cat {ENV_FILE}")),
            "JACKTV_PUBLIC_IP=203.0.113.9"
        );
    }
}

mod moved_server {
    use super::*;

    fn boot_with_old_address() -> Environment {
        let environment = boot_with_public_address();
        environment.run_ok(&format!(
            "mkdir /etc/jacktv && echo JACKTV_PUBLIC_IP=203.0.113.5 > {ENV_FILE}"
        ));

        environment
    }

    #[test]
    fn needs_terminal() {
        let environment = boot_with_old_address();

        let install = environment.run_install_without_terminal("");

        assert_eq!(install.status, 1);
        assert_eq!(
            environment.run_ok(&format!("cat {ENV_FILE}")),
            "JACKTV_PUBLIC_IP=203.0.113.5"
        );
    }

    #[test]
    fn offers_new_address() {
        let environment = boot_with_old_address();

        let install = environment.run_install_in_terminal("\\r");

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert_eq!(
            environment.run_ok(&format!("cat {ENV_FILE}")),
            "JACKTV_PUBLIC_IP=203.0.113.9"
        );
    }
}

mod canceled_question {
    use super::*;

    #[test]
    fn changes_nothing() {
        const SHOW_CURSOR: &str = "\x1b[?25h";

        let environment = Environment::boot_before_install(&IMAGE);

        let install = environment.run_install_in_terminal("\\003");

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .ends_with(&format!("{SHOW_CURSOR}Canceled. Nothing was changed.\r\n")),
            "{:?}",
            install.stdout
        );
        assert_nothing_created(&environment);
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
        assert_nothing_created(&environment);
    }
}
