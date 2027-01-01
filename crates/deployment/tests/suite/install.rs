use std::time::Duration;

use deployment::{Environment, FAKE_CURL, JACKUI_URL, list_images, wait_until};

use super::IMAGE;

const DATA_DIR: &str = "/var/lib/jacktv";
const ENV_FILE: &str = "/etc/jacktv/env";

fn boot_with_public_address() -> Environment {
    let environment = Environment::boot_with_fake_units(&IMAGE);
    environment.run_ok(
        "ip address add 203.0.113.9/32 dev lo
         ip route replace default $(ip route show default | cut -d ' ' -f 2-5) src 203.0.113.9",
    );

    environment
}

fn assert_nothing_created(environment: &Environment) {
    environment.run_ok(&format!(
        "! test -e {DATA_DIR} && ! test -e /etc/jacktv && ! getent passwd jacktv > /dev/null &&
         ! test -e /etc/containers/systemd/jacktv.pod && ! test -e /etc/systemd/system/jacktv.service"
    ));
}

mod fresh_server {
    use super::*;

    #[test]
    fn creates_settings() {
        let environment = Environment::boot_before_install(&IMAGE);
        let _pebble = environment.prepare_install();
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
                "cd {DATA_DIR} && find . -name '*.json' -o -name gluetun.conf -o -name setup_finished \
                     -o -printf '%p %u:%g %m\n' | sort"
            )),
            ". jacktv:jacktv 700\n\
             ./jackett_api_key.txt jacktv:jacktv 644\n\
             ./jackui.env jacktv:jacktv 600\n\
             ./postgres.env jacktv:jacktv 600\n\
             ./vpn.env jacktv:jacktv 600\n\
             ./wireguard jacktv:jacktv 700\n\
             ./wireguard/wg0.conf jacktv:jacktv 600"
        );

        let read_checksums = || {
            environment.run_ok(&format!(
                "cd {DATA_DIR} && sha256sum *.env *.txt */wg0.conf"
            ))
        };
        let checksums = read_checksums();
        assert_eq!(environment.run_install_as("root").status, 0);
        assert_eq!(read_checksums(), checksums);

        wait_until("JackUI is healthy", Duration::from_secs(240), || {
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
        let environment = Environment::boot_with_fake_units(&IMAGE);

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
        let environment = Environment::boot_with_fake_units(&IMAGE);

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
        let environment = Environment::boot_with_fake_units(&IMAGE);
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
                .ends_with("Canceled. The units and settings are unchanged.\r\n"),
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
        let environment = Environment::boot_with_fake_units(&IMAGE);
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

        let environment = Environment::boot_with_fake_units(&IMAGE);

        let install = environment.run_install_in_terminal("\\003");

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install.stdout.ends_with(&format!(
                "{SHOW_CURSOR}Canceled. The units and settings are unchanged.\r\n"
            )),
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

        let environment = Environment::boot_with_fake_units(&IMAGE);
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

mod missing_program {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = Environment::boot_before_install(&IMAGE);
        environment.run_ok("rm /usr/bin/podman /usr/bin/curl /usr/bin/pkaction");

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 1);
        assert_eq!(install.stdout, "");
        assert_eq!(
            install.stderr,
            "error: 'jacktv install' needs these packages: podman, curl, polkitd\n"
        );
        assert_nothing_created(&environment);
    }
}

mod failed_pull {
    use super::*;

    #[test]
    fn can_be_repeated() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.replace_command(
            "podman",
            r#"case "$1" in
image) exit 1 ;;
pull) test -e /tmp/network && echo "$2" >> /tmp/pulled ;;
*) exec /usr/bin/podman "$@" ;;
esac"#,
        );

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 1);
        assert!(
            install.stderr.starts_with("error: can't pull the image '"),
            "{}",
            install.stderr
        );
        environment.run_ok("! test -e /etc/containers/systemd/jacktv.pod");

        environment.run_ok("touch /tmp/network");
        assert_eq!(environment.run_install_as("root").status, 0);
        let mut images = list_images();
        images.sort();
        assert_eq!(
            environment.run_ok("LC_ALL=C sort -u /tmp/pulled"),
            images.join("\n")
        );
        environment.run_ok("test -e /etc/containers/systemd/jacktv.pod");
    }
}

mod replaced_image {
    use super::*;

    #[test]
    fn is_removed_if_unused() {
        let environment = Environment::boot_before_install(&IMAGE);
        environment.replace_command("curl", FAKE_CURL);
        // only creates the units because the images can't run
        environment.replace_command(
            "systemctl",
            r#"case "$1" in cat | daemon-reload) exec /usr/bin/systemctl "$@" ;; esac"#,
        );
        assert_eq!(environment.run_install_as("root").status, 0);
        environment.run_ok(
            r#"set -e
             units=/etc/containers/systemd
             for name in jackett jackui postgres caddy mine; do
                 echo $name > /tmp/$name
                 tar -c -C /tmp $name | podman import --quiet - localhost/old-$name:1
             done
             for name in jackett jackui postgres caddy; do
                 sed -i "s|^Image=.*|Image=localhost/old-$name:1|" $units/jacktv-$name.container
             done
             vpn=$(sed -n s/^Image=//p $units/jacktv-vpn.container)
             podman tag $vpn localhost/same-vpn:1
             sed -i "s|^Image=.*|Image=localhost/same-vpn:1|" $units/jacktv-vpn.container
             podman create --name other localhost/old-jackett:1 true
             mkdir -p $units/jacktv-postgres.container.d
             printf '[Container]\nImage=localhost/old-postgres:1\n' \
                 > $units/jacktv-postgres.container.d/image.conf"#,
        );

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert_eq!(
            environment.run_ok(
                "podman images --format '{{.Repository}}' | grep localhost | LC_ALL=C sort"
            ),
            "localhost/old-jackett\nlocalhost/old-mine\nlocalhost/old-postgres\n\
             localhost/same-vpn"
        );
    }
}

mod broken_unit_file {
    use super::*;

    #[test]
    fn is_replaced() {
        const CADDYFILE: &str = "/etc/containers/systemd/Caddyfile";

        let environment = Environment::boot_with_fake_units(&IMAGE);
        // isn't valid UTF-8
        environment.run_ok(&format!("printf '# caf\\351' > {CADDYFILE}"));

        let install = environment.run_install_as("root");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert!(
            install.stdout.contains(&format!("Replaced '{CADDYFILE}'.")),
            "{}",
            install.stdout
        );
        environment.run_ok(&format!("grep -q reverse_proxy {CADDYFILE}"));
    }
}

mod ctrl_c_during_systemctl {
    use super::*;

    #[test]
    fn keeps_units() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.replace_command(
            "systemctl",
            r#"[ "$1" = daemon-reload ] || exit 0
echo Waiting > /dev/tty
exec sleep 30"#,
        );
        // saves the address because the first run asks for a domain
        environment.run_ok(&format!(
            "mkdir /etc/jacktv && echo JACKTV_PUBLIC_IP=203.0.113.5 > {ENV_FILE}"
        ));

        let install = environment.run_install_while_waiting("", "printf '\\003'");

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Canceled. Everything that was installed stays."),
            "{}",
            install.stdout
        );
        environment.run_ok("test -e /etc/containers/systemd/jacktv.pod");
    }
}

mod ctrl_c_after_dns_wait {
    use super::*;

    #[test]
    fn keeps_units() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.replace_command("curl", "exit 1");
        // only looks up names in `/etc/hosts` because the tests don't send DNS queries
        environment.run_ok("sed -i 's/^hosts:.*/hosts: files/' /etc/nsswitch.conf");

        let install = environment.run_install_with_steps(
            "--public-ip 203.0.113.5 --domain watch.example.com",
            &[
                (
                    "Waiting for watch.example.com to resolve",
                    "echo 203.0.113.5 watch.example.com >> /etc/hosts",
                ),
                ("Waiting for https://watch.example.com", "printf '\\003'"),
            ],
        );

        assert_eq!(install.status, 130, "{}", install.stdout);
        for text in [
            "Waiting for https://watch.example.com",
            "Canceled. Everything that was installed stays.",
        ] {
            assert!(install.stdout.contains(text), "{}", install.stdout);
        }
        environment.run_ok("test -e /etc/containers/systemd/jacktv.pod");
    }
}

mod second_install {
    use super::*;

    #[test]
    fn stops_until_first_ends() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.replace_command(
            "systemctl",
            "[ \"$1\" = daemon-reload ] || exit 0\ntouch /tmp/reloading\nexec sleep 300",
        );
        environment.run_ok(
            "setsid jacktv install --public-ip 203.0.113.5 > /dev/null 2>&1 < /dev/null &
             echo $! > /tmp/pid
             timeout 60 sh -c 'until test -e /tmp/reloading; do sleep 0.1; done'",
        );

        let second = environment.run_install_as("root");

        assert_eq!(second.status, 1);
        assert_eq!(second.stdout, "");
        assert_eq!(
            second.stderr,
            "error: 'jacktv install' is already running\n"
        );

        // kills only `jacktv` because the command that it has started must not keep the lock
        environment.run_ok("kill -KILL $(cat /tmp/pid) && pgrep -x sleep -a | grep 300");
        environment.replace_command("systemctl", "");
        let third = environment.run_install_as("root");

        assert_eq!(third.status, 0, "{}", third.stderr);
    }
}

mod without_root {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = Environment::boot_with_fake_units(&IMAGE);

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
