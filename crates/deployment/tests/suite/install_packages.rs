use std::time::Duration;

use deployment::{Environment, JACKUI_URL, PUBLIC_ADDRESS, wait_until};

use super::{IMAGE, install::assert_nothing_created};

const OPTIONS: &str = "--public-ip 203.0.113.5";
const QUESTION: &str = "Install them with apt?";

/// Calls of the fake `apt-get`, 1 per line.
const APT_LOG: &str = "/tmp/apt-log";

/// Boots a server without Podman and polkit, where fake commands replace apt. `apt-get install`
/// runs `install` before it adds both programs.
fn boot_without_podman(install: &str) -> Environment {
    let environment = Environment::boot_with_fake_units(&IMAGE);
    environment.run_ok(
        "set -e
         rm /usr/local/bin/podman
         mkdir /root/packages
         mv /usr/bin/podman /usr/bin/pkaction /root/packages",
    );
    environment.replace_command("apt-cache", "echo '  Candidate: 5.4.2+ds1-2+b2'");
    environment.replace_command(
        "apt-get",
        &format!(
            r#"[ "$1" = --version ] && exit
echo "$DEBIAN_FRONTEND $NEEDRESTART_SUSPEND $(readlink /proc/self/fd/0) $*" >> {APT_LOG}
case "$*" in
*" install "*--download-only*) ;;
*" install "*)
    {install}
    mv /root/packages/* /usr/bin
    ;;
esac"#
        ),
    );

    environment
}

fn assert_apt_did_not_run(environment: &Environment) {
    environment.run_ok(&format!("! test -e {APT_LOG}"));
    assert_nothing_created(environment);
}

mod without_podman {
    use super::*;

    const ERROR: &str = "error: 'jacktv install' needs these packages: podman, polkitd";
    const COMMAND: &str = "sudo apt-get update && \
                           sudo apt-get install --no-install-recommends podman polkitd";

    #[test]
    fn asks_first() {
        let environment = boot_without_podman("");

        let install = environment.run_install_with_steps(
            "",
            &[
                (QUESTION, "printf '\\r'"),
                ("Public IPv4", "printf '203.0.113.5\\r'"),
                ("Domain", "printf '\\r'"),
            ],
        );

        assert!(
            install
                .stdout
                .contains("These packages are missing: podman, polkitd\r\n"),
            "{}",
            install.stdout
        );
        assert_eq!(install.status, 0, "{}", install.stdout);
        assert_eq!(
            environment.run_ok(&format!("cat {APT_LOG}")),
            [
                "update",
                "install --download-only --yes --no-install-recommends podman polkitd",
                "install --yes --no-install-recommends podman polkitd",
            ]
            .map(|arguments| format!(
                "noninteractive 1 /dev/null --option DPkg::Lock::Timeout=120 \
                 --option Dpkg::Options::=--force-confdef \
                 --option Dpkg::Options::=--force-confold {arguments}"
            ))
            .join("\n")
        );
    }

    #[test]
    fn stops_without_yes() {
        let environment = boot_without_podman("");

        for (keys, status, message) in [
            ("no\\r", 1, COMMAND),
            ("\\033[C\\r", 1, COMMAND),
            ("\\033", 1, COMMAND),
            (
                "\\003",
                130,
                "Canceled. The units and settings are unchanged.",
            ),
        ] {
            let install = environment.run_install_in_terminal(keys);

            assert_eq!(install.status, status, "{keys}: {}", install.stdout);
            assert!(
                install.stdout.ends_with(&format!("{message}\r\n")),
                "{keys}: {}",
                install.stdout
            );
            assert_apt_did_not_run(&environment);
        }
    }

    #[test]
    fn needs_terminal_and_apt() {
        let environment = boot_without_podman("");

        let install = environment.run_install_without_terminal(OPTIONS);

        assert_eq!(install.status, 1);
        assert_eq!(install.stdout, "");
        assert_eq!(
            install.stderr,
            format!("{ERROR}\n\nInstall them with:\n\n{COMMAND}\n")
        );
        assert_apt_did_not_run(&environment);

        environment.run_ok("rm /usr/local/bin/apt-get /usr/bin/apt-get");
        let install = environment.run_install_without_answers(OPTIONS);

        assert_eq!(install.status, 1);
        assert_eq!(install.stdout, format!("{ERROR}\r\n"));
        assert_nothing_created(&environment);
    }

    #[test]
    fn works_without_sbin_in_path() {
        // fails like dpkg, which needs programs from `/usr/sbin`
        let environment = boot_without_podman("command -v ldconfig || exit 2");
        // sets the `PATH` that root has after `su` without `-`
        environment
            .run_ok("sed -i '2i export PATH=/usr/local/bin:/usr/bin:/bin' /usr/local/bin/jacktv");

        let install = environment.run_install_with_steps(
            OPTIONS,
            &[(QUESTION, "printf '\\r'"), ("Domain", "printf '\\r'")],
        );

        assert!(
            install
                .stdout
                .contains("These packages are missing: podman, polkitd\r\n"),
            "{}",
            install.stdout
        );
        assert_eq!(install.status, 0, "{}", install.stdout);
    }

    #[test]
    fn can_be_repeated_after_error() {
        let environment = boot_without_podman(
            "test -e /tmp/network || { echo 'E: Unable to fetch' >&2; exit 100; }",
        );
        let failed = environment.run_install_with_steps(OPTIONS, &[(QUESTION, "printf 'y\\r'")]);

        assert_eq!(failed.status, 1, "{}", failed.stdout);
        for text in [
            "E: Unable to fetch",
            "error: 'apt-get install' failed (exit status: 100)",
        ] {
            assert!(failed.stdout.contains(text), "{}", failed.stdout);
        }
        assert_nothing_created(&environment);

        environment.run_ok("touch /tmp/network");
        let repeated = environment.run_install_with_steps(
            OPTIONS,
            &[(QUESTION, "printf 'y\\r'"), ("Domain", "printf '\\r'")],
        );

        assert_eq!(repeated.status, 0, "{}", repeated.stdout);
    }

    #[test]
    fn stops_download_after_ctrl_c() {
        let environment = boot_without_podman("");
        environment.replace_command(
            "apt-get",
            r#"case "$*" in
*--download-only*)
    echo Downloading
    exec sleep 30
    ;;
*" install "*) mv /root/packages/* /usr/bin ;;
esac"#,
        );

        let install = environment.run_install_with_steps(
            OPTIONS,
            &[
                (QUESTION, "printf 'y\\r'"),
                ("Downloading", "printf '\\003'"),
            ],
        );

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .ends_with("Canceled. The units and settings are unchanged.\r\n"),
            "{}",
            install.stdout
        );
        environment.run_ok("! test -e /usr/bin/podman");
        assert_nothing_created(&environment);
    }

    #[test]
    fn finishes_packages_after_ctrl_c() {
        // only ends after `install` has printed its message
        let environment = boot_without_podman(
            "echo Unpacking
             timeout 10 sh -c 'until test -e /tmp/message-shown; do sleep 0.1; done' || exit 1",
        );

        let install = environment.run_install_with_steps(
            OPTIONS,
            &[
                (QUESTION, "printf 'y\\r'"),
                ("Unpacking", "printf '\\003'"),
                (
                    "The running installation finishes first",
                    "touch /tmp/message-shown",
                ),
            ],
        );

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Canceled. Everything that was installed stays."),
            "{}",
            install.stdout
        );
        environment.run_ok("test -e /usr/bin/podman");
        assert_nothing_created(&environment);
    }

    #[test]
    fn waits_for_other_apt() {
        for (lock, action) in [
            ("/var/lib/apt/lists/lock", "update"),
            ("/var/cache/apt/archives/lock", "install"),
        ] {
            let environment = boot_without_podman("");
            // locks the file like apt, which uses `fcntl`
            environment.run_ok(&format!(
                r#"cat > /tmp/lock.pl <<'EOF'
use Fcntl;
open(my $file, '>>', '{lock}') or die;
my $range = pack('s s x4 q q i x4', F_WRLCK, 0, 0, 0, 0);
fcntl($file, F_SETLK, $range) or die;
open(my $pid, '>', '/tmp/lock-pid') or die;
print $pid $$;
close($pid);
sleep;
EOF
mkdir -p "$(dirname {lock})"
setsid perl /tmp/lock.pl > /dev/null 2>&1 < /dev/null &
timeout 10 sh -c 'until test -s /tmp/lock-pid; do sleep 0.1; done'"#
            ));

            let install = environment.run_install_with_steps(
                OPTIONS,
                &[
                    (QUESTION, "printf '\\r'"),
                    (
                        "Waiting for another program",
                        &format!(
                            "grep -q ' {action}' {APT_LOG} && touch /tmp/too-early
                             kill $(cat /tmp/lock-pid)"
                        ),
                    ),
                    ("Domain", "printf '\\r'"),
                ],
            );

            assert_eq!(install.status, 0, "{lock}: {}", install.stdout);
            environment.run_ok("! test -e /tmp/too-early");
        }
    }

    #[test]
    fn checks_again_after_apt() {
        for (install, error) in [
            (
                "rm /root/packages/pkaction",
                "error: 'jacktv install' needs these packages: polkitd",
            ),
            (
                "printf '#!/bin/sh\\necho podman version 5.3.2\\n' > /root/packages/podman",
                "error: 'jacktv install' needs Podman 5.4 or newer, got '5.3.2'",
            ),
        ] {
            let environment = boot_without_podman(install);

            let install =
                environment.run_install_with_steps(OPTIONS, &[(QUESTION, "printf '\\r'")]);

            assert_eq!(install.status, 1, "{}", install.stdout);
            assert!(install.stdout.contains(error), "{}", install.stdout);
            assert_nothing_created(&environment);
        }
    }

    #[test]
    fn stops_after_failed_update() {
        let environment = boot_without_podman("");
        environment.replace_command(
            "apt-get",
            &format!(
                r#"[ "$1" = --version ] && exit
echo "$*" >> {APT_LOG}
exit 100"#
            ),
        );

        let install = environment.run_install_with_steps(OPTIONS, &[(QUESTION, "printf '\\r'")]);

        assert_eq!(install.status, 1, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("error: 'apt-get update' failed (exit status: 100)"),
            "{}",
            install.stdout
        );
        environment.run_ok(&format!("! grep -q ' install ' {APT_LOG}"));
        assert_nothing_created(&environment);
    }

    #[test]
    fn rejects_old_candidate() {
        let environment = boot_without_podman("");
        environment.replace_command("apt-cache", "echo '  Candidate: 4.9.3+ds1-1'");

        let install = environment.run_install_with_steps(OPTIONS, &[(QUESTION, "printf 'y\\r'")]);

        assert_eq!(install.status, 1, "{}", install.stdout);
        assert!(
            install.stdout.contains(
                "error: 'jacktv install' needs Podman 5.4 or newer, but apt only has '4.9.3+ds1-1'"
            ),
            "{}",
            install.stdout
        );
        environment.run_ok(&format!("! grep -q ' install ' {APT_LOG}"));
        assert_nothing_created(&environment);
    }
}

mod canceled_next_question {
    use super::*;

    #[test]
    fn keeps_packages() {
        let environment = boot_without_podman("");

        let install = environment.run_install_with_steps(
            "",
            &[
                (QUESTION, "printf '\\r'"),
                ("Public IPv4", "printf '\\003'"),
            ],
        );

        assert_eq!(install.status, 130, "{}", install.stdout);
        assert!(
            install
                .stdout
                .contains("Canceled. Everything that was installed stays."),
            "{}",
            install.stdout
        );
        assert_nothing_created(&environment);
    }
}

mod without_systemd {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = boot_without_podman("");
        environment.run_ok("rm /usr/local/bin/systemctl /usr/bin/systemctl");

        let install = environment.run_install_without_answers(OPTIONS);

        assert_eq!(install.status, 1, "{}", install.stdout);
        assert_eq!(install.stdout, "error: 'jacktv install' needs systemd\r\n");
        assert_apt_did_not_run(&environment);
    }
}

mod old_podman {
    use super::*;

    #[test]
    fn is_rejected_without_question() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.replace_command("podman", "echo podman version 4.9.3");
        environment.run_ok("rm /usr/bin/pkaction");

        let install = environment.run_install_without_answers(OPTIONS);

        assert_eq!(install.status, 1);
        assert_eq!(
            install.stdout,
            "error: 'jacktv install' needs Podman 5.4 or newer, got '4.9.3'\r\n"
        );
        assert_nothing_created(&environment);
    }
}

mod podman_without_recommended_packages {
    use super::*;

    #[test]
    fn needs_the_rest() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        environment.run_ok("dpkg --purge --force-depends catatonit nftables ca-certificates");

        let install = environment.run_install_without_terminal(OPTIONS);

        assert_eq!(install.status, 1);
        assert!(
            install.stderr.starts_with(
                "error: 'jacktv install' needs these packages: catatonit, nftables, \
                 ca-certificates\n"
            ),
            "{}",
            install.stderr
        );
        assert_nothing_created(&environment);
    }
}

mod fresh_server {
    use super::*;

    /// Downloads the packages from the servers of Debian or Ubuntu.
    #[test]
    fn runs_with_installed_packages() {
        let environment = Environment::boot_before_install(&IMAGE);
        let _pebble = environment.prepare_install();
        environment.run_ok(&format!(
            "install -d -m 700 /var/lib/jacktv /var/lib/jacktv/wireguard
             cat > /var/lib/jacktv/wireguard/wg0.conf <<'EOF'\n{}\nEOF",
            environment.vpn_server.client_config()
        ));
        environment.run_ok(
            "set -e
             export DEBIAN_FRONTEND=noninteractive
             apt-get purge --yes --auto-remove ca-certificates catatonit crun curl iptables \
                 netavark nftables podman polkitd
             apt-get clean",
        );

        let install = environment.run_install_with_steps(
            &format!("--public-ip {PUBLIC_ADDRESS}"),
            &[(QUESTION, "printf 'y\\r'"), ("Domain", "printf '\\r'")],
        );

        // shows the size of apt's download with `--nocapture`
        println!("{}", install.stdout);
        assert_eq!(install.status, 0, "{}", install.stdout);
        let page = environment.request_public(&format!("-f https://{PUBLIC_ADDRESS}/"));
        assert!(page.stdout.contains("<title>"), "{}", page.stderr);
        environment.assert_caddy_only_used_pebble();
        // JackUI needs polkit's rule, the network and the pod
        wait_until("JackUI is healthy", Duration::from_secs(240), || {
            let health = environment.run(&format!("curl -fsS {JACKUI_URL}/healthz"));
            health.status == 0
        });
    }
}
