use std::{fs, io, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};

use super::{Setup, file_with_address};
use crate::{
    Answer, SESSION_COOKIE, send,
    vpn::{
        FILE,
        fakes::{Behavior, CONTROL_KEY, JACKUI_UNIT, response},
    },
};

pub(super) async fn request_report(setup: &Setup, token: &str) -> Answer {
    let request = Request::get("/api/vpn/report")
        .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
        .body(Body::empty())
        .unwrap();

    send(setup.server.app.clone(), request).await
}

pub(super) async fn read_report(setup: &Setup) -> String {
    let answer = request_report(setup, &setup.tokens.admin).await;
    assert_eq!(answer.status, StatusCode::OK);
    answer.body
}

fn jackui_exits() -> Behavior {
    Behavior {
        start_app: |unit, _| Ok(unit != JACKUI_UNIT),
        ..Behavior::default()
    }
}

mod failed_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn has_all_facts() {
        let setup = Setup::new(Behavior {
            delay: Duration::from_millis(1240),
            log: |unit| Some(format!("2026-12-30T10:00:00+00:00 app[7]: end of {unit}\n")),
            ..jackui_exits()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let answer = request_report(&setup, &setup.tokens.admin).await;

        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            answer.headers[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            without_times(&answer.body),
            format!(
                "\
jacktv {}
system: Example Linux 13
Podman: 5.4.2
processor: {}

failed step: start_jackui
command: systemctl start --job-mode=ignore-requirements jacktv-jackui
reason: app_not_started
cause: exit_code code=1 unit=\"jacktv-jackui\"

start_gluetun: done
check_address: done
check_kill_switch: done
start_jackett: done
start_jackui: failed

log of jacktv-jackui:
2026-12-30T10:00:00+00:00 app[7]: end of jacktv-jackui.service
",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::ARCH
            )
        );
        assert!(answer.body.contains("start_jackett: done, 1.24"));
    }

    /// Cuts the time off each step because it can be some milliseconds longer.
    fn without_times(report: &str) -> String {
        report
            .lines()
            .map(|line| line.split_once(", ").map_or(line, |(step, _)| step))
            .map(|line| format!("{line}\n"))
            .collect()
    }
}

mod failed_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn has_requested_address() {
        let setup = Setup::new(Behavior {
            health: |_| Some(response(503, "")),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let report = read_report(&setup).await;

        let jackui = setup.system.settings(setup.server.data_dir.path()).jackui;
        assert!(
            report.contains(&format!("command: GET http://{jackui}/healthz\n")),
            "{report}"
        );
    }
}

mod failed_vpn {
    use super::*;

    #[tokio::test]
    async fn has_vpn_log() {
        let setup = Setup::new(Behavior {
            start: || Ok(false),
            log: |_| Some("end of VPN".to_owned()),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let report = read_report(&setup).await;

        assert!(report.contains("command: systemctl start jacktv-vpn\n"));
        assert!(report.ends_with("log of jacktv-vpn:\nend of VPN\n"));
    }
}

mod vpn_gone_before_app_start {
    use super::*;

    #[tokio::test]
    async fn has_both_logs() {
        let setup = Setup::new(Behavior {
            start_app: |_, _| Ok(false),
            stderr: "A dependency job for jacktv-jackett.service failed.",
            show_unit: |_| Some("ActiveState=inactive"),
            log: |unit| Some(format!("end of {unit}")),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let report = read_report(&setup).await;

        assert!(report.contains("log of jacktv-jackett:\nend of jacktv-jackett.service\n"));
        assert!(report.contains("log of jacktv-vpn:\n"));
    }
}

mod failed_pod {
    use super::*;

    #[tokio::test]
    async fn has_no_log() {
        let setup = Setup::new(Behavior {
            start: || Ok(false),
            stderr: "A dependency job for jacktv-vpn.service failed.",
            show_unit: |unit| {
                (unit == "jacktv-pod.service").then_some(
                    "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=125",
                )
            },
            log: |_| Some("end of VPN".to_owned()),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let report = read_report(&setup).await;

        assert!(report.contains("cause: exit_code code=125 unit=\"jacktv-pod\"\n"));
        assert!(
            report.ends_with("log of jacktv-vpn:\nend of VPN\n"),
            "{report}"
        );
    }
}

mod missing_podman {
    use super::*;

    #[tokio::test]
    async fn is_left_out() {
        for podman in [
            (|| Err(io::ErrorKind::NotFound.into())) as fn() -> io::Result<String>,
            || Ok(String::new()),
        ] {
            let setup = Setup::new(Behavior {
                podman,
                ..jackui_exits()
            })
            .await;
            setup.save(&file_with_address()).await;
            setup.result().await;

            assert!(!read_report(&setup).await.contains("Podman"));
        }
    }
}

mod old_log {
    use super::*;

    // it can have values from the WireGuard file that the new file has replaced
    #[tokio::test]
    async fn is_left_out() {
        let setup = Setup::new(jackui_exits()).await;
        let log = setup.server.data_dir.path().join("logs/jacktv-jackui.log");
        fs::write(&log, "old private key").unwrap();
        // the clock of the file system can be some milliseconds late
        tokio::time::sleep(Duration::from_millis(20)).await;

        setup.save(&file_with_address()).await;
        setup.result().await;

        let report = read_report(&setup).await;
        assert!(!report.contains("old private key"));
        assert!(report.ends_with("log of jacktv-jackui:\nno log from this run\n"));
    }
}

mod missing_log {
    use super::*;

    #[tokio::test]
    async fn is_named() {
        let setup = Setup::new(jackui_exits()).await;

        setup.save(&file_with_address()).await;
        setup.result().await;

        assert!(
            read_report(&setup)
                .await
                .ends_with("can't read the log: No such file or directory (os error 2)\n")
        );
    }
}

mod private_values {
    use super::*;

    fn systemctl_fails() -> Behavior {
        Behavior {
            start_app: |_, _| Err(io::Error::other("no \"admin-password\" at 198.51.100.7")),
            show_unit: |_| Some("ActiveState=active\nResult=success"),
            ..Behavior::default()
        }
    }

    #[tokio::test]
    async fn are_replaced() {
        let setup = Setup::new(Behavior {
            log: |_| {
                Some(
                    "key control-key {\"apikey\":\"control-key\"}
database password, admin-password, 0123456789ABCDEF
private+key/0= public+key/0= 10.0.0.2 vpn.example.com 203.0.113.7
from 192.0.2.1 to 198.51.100.7, 192.0.2.99 and 127.0.0.1 by ada and bob
http://192.0.2.1:8989/invite/abc
"
                    .to_owned(),
                )
            },
            ..jackui_exits()
        })
        .await;
        setup.save(FILE).await;
        setup.result().await;

        let report = read_report(&setup).await;

        for value in [
            CONTROL_KEY,
            "database",
            "admin-password",
            "0123456789",
            "private+key",
            "public+key",
            "10.0.0.2",
            "example.com",
            "203.0.113.7",
            "192.0.2",
            "198.51.100.7",
            "ada",
            "bob",
            "invite",
        ] {
            assert!(
                !report.to_lowercase().contains(value),
                "{value} in {report}"
            );
        }
        assert!(report.contains(
            "from <server address> to <VPN address>, <address> and 127.0.0.1 by <account name> and <account name>\n"
        ));
        assert!(report.contains("<VPN server> <VPN server>\n"));
    }

    #[tokio::test]
    async fn are_replaced_in_cause() {
        let setup = Setup::new(systemctl_fails()).await;
        setup.save(FILE).await;
        setup.result().await;

        let report = read_report(&setup).await;

        assert!(
            report.contains(
                "cause: systemctl error=\"no \\\"<JACKUI_ADMIN_PASSWORD>\\\" at <VPN address>\"\n"
            ),
            "{report}"
        );
    }

    #[tokio::test]
    async fn unreadable_file_leaves_error_out() {
        let setup = Setup::new(systemctl_fails()).await;
        setup.system.hold_app_starts();
        setup.save(&file_with_address()).await;
        setup.wait_for_call(super::super::START_JACKETT, 1).await;
        // isn't UTF-8
        fs::write(setup.server.data_dir.path().join("jackui.env"), [0xff]).unwrap();
        setup.system.app_starts.add_permits(3);
        setup.result().await;

        let report = read_report(&setup).await;

        assert!(
            report.contains("reason: app_not_started\ncause: systemctl\n"),
            "{report}"
        );
    }

    #[tokio::test]
    async fn unreadable_file_leaves_log_out() {
        for file in [
            "vpn.env",
            "postgres.env",
            "jackui.env",
            "jackett_api_key.txt",
            "wireguard/wg0.conf",
            "wireguard/gluetun.conf",
        ] {
            let setup = Setup::new(Behavior {
                log: |_| Some("secret line".to_owned()),
                ..jackui_exits()
            })
            .await;
            setup.system.hold_app_starts();
            setup.save(&file_with_address()).await;
            setup.wait_for_call(super::super::START_JACKETT, 1).await;
            // isn't UTF-8
            fs::write(setup.server.data_dir.path().join(file), [0xff]).unwrap();
            setup.system.app_starts.add_permits(3);
            setup.result().await;

            let report = read_report(&setup).await;
            assert!(!report.contains("secret line"));
            assert!(
                report.ends_with(&format!(
                    "log of jacktv-jackui: left out because jacktv can't read '{file}'\n"
                )),
                "{report}"
            );
        }
    }
}

mod no_failure {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let setup = Setup::new(Behavior::default()).await;
        let before = request_report(&setup, &setup.tokens.admin).await;
        setup.save(&file_with_address()).await;
        setup.result().await;
        let after = request_report(&setup, &setup.tokens.admin).await;

        for answer in [before, after] {
            assert_eq!(answer.status, StatusCode::NOT_FOUND);
            assert_eq!(answer.body, "");
        }
    }
}

mod new_run {
    use super::*;

    #[tokio::test]
    async fn removes_report() {
        let setup = Setup::new(jackui_exits()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;
        setup.system.hold_starts();

        setup.save(&file_with_address()).await;

        let answer = request_report(&setup, &setup.tokens.admin).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
}

mod other_people {
    use super::*;

    #[tokio::test]
    async fn get_no_report() {
        let setup = Setup::new(jackui_exits()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let friend = request_report(&setup, &setup.tokens.friend).await;
        let nobody = request_report(&setup, "").await;

        assert_eq!(friend.status, StatusCode::FORBIDDEN);
        assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
        for answer in [friend, nobody] {
            assert_eq!(answer.body, "");
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }
    }
}
