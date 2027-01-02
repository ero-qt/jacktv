use std::{env::consts::ARCH, fs};

use deployment::{Environment, INSTALL_SCRIPT, release_file, repo_path};

use super::IMAGE;

const PROGRAM: &str = "/usr/local/bin/jacktv";

fn boot_with_release(program: &str) -> Environment {
    let environment = Environment::boot(&IMAGE);
    environment.add_release(program);

    environment
}

/// Runs `action` and checks that it doesn't change the installed program or leave files behind.
fn assert_unchanged(environment: &Environment, action: impl FnOnce()) {
    // lists the inodes too because a replaced file can look the same otherwise
    let list_programs = || environment.run_ok("ls -Ali /usr/local/bin");
    let programs = list_programs();

    action();

    assert_eq!(list_programs(), programs);
}

fn assert_stops(environment: &Environment, error: &str) {
    assert_unchanged(environment, || {
        let install = environment.run_install_script("");

        assert_eq!(install.status, 1, "{}", install.stderr);
        assert!(
            install.stderr.ends_with(&format!("error: {error}\n")),
            "{}",
            install.stderr
        );
    });
}

mod wrong_checksum {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");
        environment.replace_command("jacktv", "echo old");
        environment.run_ok(&format!("echo >> {}", release_file(ARCH)));

        assert_stops(
            &environment,
            &format!(
                "the checksum of \
                 'https://github.com/ero-qt/jacktv/releases/download/1.2.3/jacktv-{ARCH}' is wrong"
            ),
        );
    }
}

mod failed_download {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");
        environment.run_ok(&format!("rm {}", release_file(ARCH)));

        assert_stops(
            &environment,
            &format!(
                "can't download \
                 'https://github.com/ero-qt/jacktv/releases/download/1.2.3/jacktv-{ARCH}'"
            ),
        );
    }
}

mod ctrl_c_during_download {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = boot_with_release("echo new");
        environment.replace_command("curl", "echo Waiting > /dev/tty\nexec sleep 30");

        assert_unchanged(&environment, || {
            // doesn't use a pipe because Ctrl+C would also stop the shell around the pipe
            let install = environment.run_in_terminal_with_steps(
                &format!("sh {INSTALL_SCRIPT}"),
                &[("Waiting", "printf '\\003'")],
            );

            assert_eq!(install.status, 130, "{}", install.stdout);
            assert!(
                install
                    .stdout
                    .ends_with("Canceled. Nothing was changed.\r\n"),
                "{}",
                install.stdout
            );
        });
    }
}

mod signal_during_download {
    use super::*;

    #[test]
    fn changes_nothing() {
        let environment = boot_with_release("echo new");

        for (signal, status) in [("HUP", 129), ("INT", 130), ("TERM", 143)] {
            environment.replace_command("curl", &format!("kill -{signal} $PPID"));

            assert_unchanged(&environment, || {
                assert_eq!(environment.run_install_script("").status, status);
            });
        }
    }
}

mod signal_during_replacement {
    use super::*;

    #[test]
    fn is_ignored() {
        let environment = boot_with_release("echo new\nkill -INT $$\necho ignored");
        environment.replace_command("mv", "kill -INT $PPID\nexec /usr/bin/mv \"$@\"");

        let install = environment.run_install_script("");

        // the program itself stops at the signal
        assert_eq!(install.status, 130, "{}", install.stderr);
        assert!(install.stdout.ends_with("new\n"), "{}", install.stdout);
        assert_eq!(install.stderr, "");
        assert_eq!(
            environment.run_ok("ls -A /usr/local/bin"),
            "curl\njacktv\nmv"
        );
    }
}

mod folder_at_program_path {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");
        environment.run_ok(&format!("mkdir {PROGRAM}"));

        assert_stops(&environment, &format!("can't replace '{PROGRAM}'"));
    }
}

mod cut_off_script {
    use super::*;

    #[test]
    fn runs_nothing() {
        let environment = boot_with_release("echo new");

        assert_unchanged(&environment, || {
            // leaves out the last 2 bytes because the script is complete without its last line
            // break
            environment.run_ok(&format!(
                "size=$(wc -c < {INSTALL_SCRIPT})
                 for length in $(seq $((size - 2))); do
                     head -c $length {INSTALL_SCRIPT} | sh > /dev/null 2>&1
                 done
                 ! test -e /tmp/downloads"
            ));
        });

        environment.run_install_script("");
        environment.run_ok("test -e /tmp/downloads");
    }
}

mod missing_value {
    use super::*;

    const ERROR: &str = "this script only works as part of a release, use \
                         'https://github.com/ero-qt/jacktv/releases/latest/download/install.sh'";

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");

        for value in ["version", "sha256_x86_64", "sha256_aarch64"] {
            environment.run_ok(&format!(
                "cp {INSTALL_SCRIPT} /srv/filled.sh
                 sed -i 's/^{value}=..*/{value}=/' {INSTALL_SCRIPT}
                 ! cmp -s {INSTALL_SCRIPT} /srv/filled.sh"
            ));
            assert_stops(&environment, ERROR);
            environment.run_ok(&format!("mv /srv/filled.sh {INSTALL_SCRIPT}"));
        }

        let template = fs::read_to_string(repo_path("install.sh")).unwrap();
        environment.write_file(INSTALL_SCRIPT, &template);
        assert_stops(&environment, ERROR);
        environment.run_ok("! test -e /tmp/downloads");
    }
}

mod unusable_server {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");

        for (system, processor, error) in [
            (
                "Linux",
                "riscv64",
                "jacktv needs an x86-64 or ARM64 processor, got 'riscv64'",
            ),
            ("FreeBSD", "x86_64", "jacktv needs Linux, got 'FreeBSD'"),
        ] {
            environment.replace_command(
                "uname",
                &format!(r#"[ "$1" = -s ] && echo {system} || echo {processor}"#),
            );
            assert_stops(&environment, error);
        }
    }
}

mod missing_command {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");

        environment.run_ok("mv /usr/bin/sha256sum /srv");
        assert_stops(&environment, "this script needs the command 'sha256sum'");
        environment.run_ok("mv /srv/sha256sum /usr/bin");

        environment.run_ok("rm /usr/local/bin/curl /usr/bin/curl");
        assert_stops(&environment, "this script needs the command 'curl'");
    }
}

mod without_root {
    use super::*;

    #[test]
    fn stops() {
        let environment = boot_with_release("echo new");

        assert_unchanged(&environment, || {
            let install = environment.run_as("nobody", &format!("sh {INSTALL_SCRIPT}"));

            assert_eq!(install.status, 1);
            assert_eq!(
                install.stderr,
                "error: this script needs root, run it with 'sudo'\n"
            );
        });
    }
}

mod finished_download {
    use super::*;

    #[test]
    fn starts_install() {
        let environment =
            boot_with_release("printf '<%s>' \"$@\"\nreadlink /proc/self/fd/0\nexit 7");

        for processor in ["x86_64", "aarch64"] {
            environment.replace_command(
                "uname",
                &format!(r#"[ "$1" = -s ] && echo Linux || echo {processor}"#),
            );

            let install = environment.run_install_script("--domain 'jacktv.example.com x'");

            assert_eq!(install.status, 7, "{}", install.stderr);
            assert!(
                install
                    .stdout
                    .ends_with("<install><--domain><jacktv.example.com x>/dev/null\n"),
                "{}",
                install.stdout
            );
            assert_eq!(
                environment.run_ok(&format!(
                    "stat -c '%U:%G %a' {PROGRAM} && tail -n 1 {PROGRAM}"
                )),
                format!("root:root 755\n# {processor}")
            );
        }
        assert_eq!(
            environment.run_ok("ls -A /usr/local/bin"),
            "curl\njacktv\nuname"
        );
    }
}

mod installed_version {
    use super::*;

    /// Installs the release again and returns whether that replaced the program.
    fn is_replaced(environment: &Environment) -> bool {
        // reads the change time too because `jacktv install` restarts the apps if it's new
        let read_state = || environment.run_ok(&format!("stat -c '%i %z' {PROGRAM}"));
        environment.run_ok("rm -f /tmp/downloads");
        let state = read_state();

        let install = environment.run_install_script("--domain jacktv.example.com");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert!(
            install
                .stdout
                .ends_with("<install><--domain><jacktv.example.com>/dev/null\n"),
            "{}",
            install.stdout
        );
        assert_eq!(
            environment.run_ok(&format!(
                "stat -c '%F %U:%G %a' {PROGRAM} && cmp {PROGRAM} {}",
                release_file(ARCH)
            )),
            "regular file root:root 755"
        );
        let is_replaced = read_state() != state;
        assert_eq!(
            environment.run("test -e /tmp/downloads").status == 0,
            is_replaced
        );
        is_replaced
    }

    #[test]
    fn is_kept_if_unchanged() {
        let environment = boot_with_release("printf '<%s>' \"$@\"\nreadlink /proc/self/fd/0");
        environment.run_install_script("");

        assert!(!is_replaced(&environment));
        for change in [
            format!("echo >> {PROGRAM}"),
            format!("chmod 775 {PROGRAM}"),
            format!("chown nobody {PROGRAM}"),
            format!("chgrp nogroup {PROGRAM}"),
            format!("mv {PROGRAM} /srv/jacktv && ln -s /srv/jacktv {PROGRAM}"),
        ] {
            environment.run_ok(&change);

            assert!(is_replaced(&environment), "{change}");
            assert!(!is_replaced(&environment), "{change}");
        }
    }
}

mod running_program {
    use super::*;

    #[test]
    fn is_replaced() {
        let environment = boot_with_release("echo new");
        // uses a copy of `sh` because Linux only protects a running binary from changes, not a
        // running script
        environment.run_ok(&format!(
            "cp /bin/sh {PROGRAM}
             setsid {PROGRAM} -c 'sleep 300; :' > /dev/null 2>&1 < /dev/null &
             echo $! > /tmp/pid"
        ));

        let install = environment.run_install_script("");

        assert_eq!(install.status, 0, "{}", install.stderr);
        assert!(install.stdout.ends_with("new\n"), "{}", install.stdout);
        assert_eq!(
            environment.run_ok("readlink /proc/$(cat /tmp/pid)/exe"),
            format!("{PROGRAM} (deleted)")
        );
    }
}

mod real_program {
    use super::*;

    #[test]
    fn asks_in_terminal() {
        let environment = Environment::boot_with_fake_units(&IMAGE);
        // the installed file is a script that starts the real program
        let program = environment.run_ok(&format!("tail -n +2 {PROGRAM}"));
        environment.add_release(&program);
        environment.run_ok(&format!("rm {PROGRAM}"));

        let install = environment.run_in_terminal_with_steps(
            &format!("cat {INSTALL_SCRIPT} | sh"),
            &[
                ("Public IPv4 address", "printf '203.0.113.5\\r'"),
                ("Domain", "printf '\\r'"),
            ],
        );

        assert_eq!(install.status, 0, "{}", install.stdout);
        assert_eq!(
            environment.run_ok("cat /etc/jacktv/env"),
            "JACKTV_PUBLIC_IP=203.0.113.5"
        );
    }
}
