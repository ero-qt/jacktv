use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
};

use rustix::process::geteuid;

fn run(arguments: &[&str]) -> Output {
    // keeps the tests from changing the computer because `install` works in the real folder
    assert!(!geteuid().is_root(), "the tests can't run as root");

    Command::new(env!("CARGO_BIN_EXE_jacktv"))
        .args(arguments)
        .output()
        .unwrap()
}

fn text(output: &[u8]) -> &str {
    str::from_utf8(output).unwrap()
}

mod help {
    use super::*;

    #[test]
    fn describes_command() {
        for (arguments, descriptions) in [
            (
                ["--help"].as_slice(),
                [
                    "Serve jacktv's setup page",
                    "Install or update jacktv's units and settings and start the setup page",
                    "Print the licenses of the packages in jacktv",
                ]
                .as_slice(),
            ),
            (
                &["install", "--help"],
                &["Install or update jacktv's units and settings and start the setup page"],
            ),
        ] {
            let output = run(arguments);

            assert_eq!(output.status.code(), Some(0));
            for description in descriptions {
                let help = text(&output.stdout);
                assert!(help.contains(description), "{help}");
            }
        }
    }
}

mod version {
    use super::*;

    #[test]
    fn is_printed() {
        let output = run(&["--version"]);

        assert_eq!(output.status.code(), Some(0));
        assert_eq!(
            text(&output.stdout),
            format!("jacktv {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

mod licenses {
    use super::*;

    #[test]
    #[ignore = "needs a build with JACKTV_LICENSE_NOTICES"]
    fn are_printed() {
        let notices = fs::read_to_string(env::var("JACKTV_LICENSE_NOTICES").unwrap()).unwrap();

        let output = run(&["licenses"]);

        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(text(&output.stdout), notices);
    }

    #[test]
    fn need_released_program() {
        let output = run(&["licenses"]);

        assert_eq!(output.status.code(), Some(1));
        assert_eq!(text(&output.stdout), "");
        assert_eq!(
            text(&output.stderr),
            "error: this build of jacktv doesn't contain the license notices, only the released \
             programs do\n"
        );
    }
}

mod unknown_command {
    use super::*;

    #[test]
    fn is_rejected() {
        let output = run(&["unknown"]);

        let error = text(&output.stderr);
        assert_eq!(output.status.code(), Some(2));
        assert!(error.contains("'unknown'"), "{error}");
    }
}

mod wrong_public_ip {
    use super::*;

    #[test]
    fn is_rejected() {
        for (address, cause) in [
            ("10.0.0.5", "'10.0.0.5' isn't a public address"),
            ("2001:db8::5", "'2001:db8::5' is an IPv6 address"),
        ] {
            let output = run(&["install", "--public-ip", address]);

            let error = text(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{error}");
            assert!(error.contains(cause), "{error}");
        }
    }
}

mod wrong_domain {
    use super::*;

    #[test]
    fn is_rejected() {
        let output = run(&["install", "--domain", "203.0.113.5"]);

        let error = text(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(
            error.contains("'203.0.113.5' is an IP address, not a domain"),
            "{error}"
        );
    }
}

mod install_without_root {
    use super::*;

    #[test]
    fn creates_nothing() {
        // compares with the state before because a computer can already have the user and folder
        let read_state = || {
            let user = Command::new("getent").args(["passwd", "jacktv"]).output();
            (Path::new("/var/lib/jacktv").exists(), user.unwrap().stdout)
        };
        let state = read_state();

        let output = run(&["install"]);

        assert_eq!(output.status.code(), Some(1));
        assert_eq!(text(&output.stdout), "");
        assert_eq!(
            text(&output.stderr),
            "error: 'jacktv install' needs root, run it with 'sudo'\n"
        );
        assert_eq!(read_state(), state);
    }
}
