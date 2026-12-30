use std::{fs, io, net::Ipv4Addr, net::SocketAddr, time::Duration};

use serde_json::{Value, json};
use server::{GLUETUN_FILE, Settings};

use super::{Setup, file_with_address};
use crate::vpn::fakes::{Behavior, PROXY_ERROR, ok, response};

async fn assert_cause(behavior: Behavior, cause: Value) {
    let setup = Setup::new(behavior).await;

    assert_cause_in(&setup, cause).await;
}

async fn assert_cause_in(setup: &Setup, cause: Value) {
    setup.save(&file_with_address()).await;
    setup.result().await;

    assert_eq!(setup.status().await["cause"], cause);
}

mod vpn_not_starting {
    use super::*;

    async fn assert_start_cause(properties: fn(&str) -> Option<&'static str>, cause: Value) {
        assert_cause(
            Behavior {
                start: || Ok(false),
                show_unit: properties,
                ..Behavior::default()
            },
            cause,
        )
        .await;
    }

    #[tokio::test]
    async fn shows_exit_code() {
        assert_start_cause(
            |_| None,
            json!({ "type": "exit_code", "unit": "jacktv-vpn", "code": 1 }),
        )
        .await;
    }

    #[tokio::test]
    async fn shows_exit_code_of_systemctl() {
        assert_start_cause(
            |_| Some("ActiveState=active\nResult=success"),
            json!({ "type": "systemctl", "error": "exit status: 1" }),
        )
        .await;
    }
}

mod refused_command {
    use super::*;

    #[tokio::test]
    async fn is_shown() {
        for stderr in [
            "Failed to start jacktv-vpn.service: Interactive authentication required.\n",
            "Failed to start jacktv-vpn.service: Access denied\n",
        ] {
            for (stop, start) in [
                ((|| Ok(true)) as fn() -> _, (|| Ok(false)) as fn() -> _),
                (|| Ok(false), || Ok(true)),
            ] {
                assert_cause(
                    Behavior {
                        stop,
                        start,
                        stderr,
                        ..Behavior::default()
                    },
                    json!({ "type": "not_allowed" }),
                )
                .await;
            }
        }
    }
}

mod missing_systemctl {
    use super::*;

    #[tokio::test]
    async fn is_shown() {
        assert_cause(
            Behavior {
                stop: || Err(io::Error::from_raw_os_error(2)),
                ..Behavior::default()
            },
            json!({ "type": "systemctl", "error": "No such file or directory (os error 2)" }),
        )
        .await;
    }
}

mod failed_dependency {
    use super::*;

    const DEPENDENCY_FAILED: &str = "A dependency job for the unit failed.\n";

    // the app still has the result of its earlier start
    #[tokio::test]
    async fn is_shown_instead_of_old_result() {
        for (vpn, cause) in [
            (
                (|unit| {
                    Some(if unit == "jacktv-vpn.service" {
                        "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=137"
                    } else {
                        "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=1"
                    })
                }) as fn(&str) -> Option<&'static str>,
                json!({ "type": "exit_code", "unit": "jacktv-vpn", "code": 137 }),
            ),
            (
                |_| Some("ActiveState=inactive\nResult=success"),
                json!({ "type": "not_running", "unit": "jacktv-vpn" }),
            ),
        ] {
            assert_cause(
                Behavior {
                    start_app: |_, _| Ok(false),
                    stderr: DEPENDENCY_FAILED,
                    show_unit: vpn,
                    ..Behavior::default()
                },
                cause,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn pod_is_shown() {
        assert_cause(
            Behavior {
                start: || Ok(false),
                stderr: DEPENDENCY_FAILED,
                show_unit: |unit| {
                    (unit == "jacktv-pod.service").then_some(
                        "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=125",
                    )
                },
                ..Behavior::default()
            },
            json!({ "type": "exit_code", "unit": "jacktv-pod", "code": 125 }),
        )
        .await;
    }
}

mod health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn shows_last_answer() {
        for (health, cause) in [
            (
                (|_| Some(response(503, ""))) as fn(Duration) -> Option<String>,
                json!({ "type": "http_status", "status": 503, "seconds": 120 }),
            ),
            (|_| None, json!({ "type": "no_answer", "seconds": 120 })),
        ] {
            assert_cause(
                Behavior {
                    health,
                    ..Behavior::default()
                },
                cause,
            )
            .await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shows_refused_connection() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.start_program_with(Settings {
            // nothing listens on port 1
            jackui: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            ..setup.system.settings(setup.server.data_dir.path())
        });

        assert_cause_in(
            &setup,
            json!({ "type": "connection_refused", "seconds": 120 }),
        )
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shows_exit_code_of_jackui() {
        assert_cause(
            Behavior {
                health: |_| Some(String::new()),
                show_unit: |unit| {
                    (unit == "jacktv-jackui.service").then_some(
                        "ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=3",
                    )
                },
                ..Behavior::default()
            },
            json!({ "type": "exit_code", "unit": "jacktv-jackui", "code": 3 }),
        )
        .await;
    }
}

mod whoami {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn shows_wrong_answer() {
        for (before_stop, cause) in [
            (None, json!({ "type": "no_answer", "seconds": 10 })),
            (
                Some(response(500, PROXY_ERROR)),
                json!({ "type": "http_status", "status": 500, "seconds": null }),
            ),
            (
                Some(ok("<!doctype html>")),
                json!({ "type": "invalid_answer", "seconds": null }),
            ),
        ] {
            assert_cause(
                Behavior {
                    before_stop,
                    ..Behavior::default()
                },
                cause,
            )
            .await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shows_limit_after_tunnel_start() {
        assert_cause(
            Behavior {
                after_restart: Some(response(500, PROXY_ERROR)),
                ..Behavior::default()
            },
            json!({ "type": "http_status", "status": 500, "seconds": 60 }),
        )
        .await;
    }

    #[tokio::test]
    async fn shows_lost_connection() {
        let setup = Setup::new(Behavior {
            before_stop: Some(String::new()),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let cause = &setup.status().await["cause"];
        assert_eq!(cause["type"], "connection_failed");
        assert_ne!(cause["error"], "");
    }

    #[tokio::test]
    async fn shows_end_of_vpn() {
        assert_cause(
            Behavior {
                before_stop: Some(String::new()),
                show_unit: |_| {
                    Some("ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=137")
                },
                ..Behavior::default()
            },
            json!({ "type": "exit_code", "unit": "jacktv-vpn", "code": 137 }),
        )
        .await;
    }
}

mod control_server {
    use super::*;

    #[tokio::test]
    async fn shows_tunnel_status() {
        assert_cause(
            Behavior {
                vpn_status: (200, r#"{"status":"stopped"}"#),
                ..Behavior::default()
            },
            json!({ "type": "tunnel_status", "status": "stopped" }),
        )
        .await;
    }

    #[tokio::test]
    async fn shows_http_status() {
        for behavior in [
            Behavior {
                vpn_status: (401, ""),
                ..Behavior::default()
            },
            Behavior {
                tunnel_stop: 401,
                ..Behavior::default()
            },
            Behavior {
                tunnel_start: 401,
                ..Behavior::default()
            },
        ] {
            assert_cause(
                behavior,
                json!({ "type": "http_status", "status": 401, "seconds": null }),
            )
            .await;
        }
    }
}

mod file {
    use super::*;

    #[tokio::test]
    async fn shows_unreadable_file() {
        let setup = Setup::new(Behavior::default()).await;
        fs::remove_file(setup.server.data_dir.path().join("vpn.env")).unwrap();

        assert_cause_in(
            &setup,
            json!({
                "type": "file",
                "operation": "read",
                "file": "vpn.env",
                "error": "No such file or directory (os error 2)",
            }),
        )
        .await;
    }

    #[tokio::test]
    async fn shows_blocked_file() {
        for (blocked_file, operation) in [
            (format!("{GLUETUN_FILE}.new"), "write"),
            (GLUETUN_FILE.to_owned(), "remove"),
        ] {
            let setup = Setup::new(Behavior::default()).await;
            fs::create_dir_all(setup.server.data_dir.path().join(blocked_file)).unwrap();
            setup.save(&file_with_address()).await;
            setup.result().await;

            let cause = &setup.status().await["cause"];
            assert_eq!(cause["operation"], operation);
            assert_eq!(cause["file"], GLUETUN_FILE);
        }
    }

    #[tokio::test]
    async fn shows_missing_key() {
        let setup = Setup::new(Behavior::default()).await;
        fs::write(setup.server.data_dir.path().join("vpn.env"), "OTHER=1").unwrap();

        assert_cause_in(&setup, json!({ "type": "no_api_key", "file": "vpn.env" })).await;
    }
}
