use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use server::Settings;
use tokio::time::sleep;

use super::{
    FINISHED, HEALTH, START, START_APPS, START_JACKETT, START_JACKUI, START_POSTGRES, STARTING,
    STOP, STOP_APPS, Setup, VPN_TEST, file_with_address, step_states,
};
use crate::{
    SESSION_COOKIE, send,
    vpn::fakes::{Behavior, JACKUI_UNIT, ok, response},
};

const HEALTH_FAILED: &str = "start_jackui request_health: app_not_started";
const ALL_DONE: [&str; 5] = ["done"; 5];

/// Checks that the run fails, stops the apps and doesn't stop the VPN.
async fn assert_failure(behavior: Behavior, failure: &str, starts: &[&str]) -> Setup {
    let setup = Setup::new(behavior).await;

    setup.save(&file_with_address()).await;

    assert_eq!(setup.result().await, failure);
    assert_eq!(
        *setup.system.calls(),
        [&VPN_TEST[..], starts, &STOP_APPS].concat()
    );
    setup
}

/// Returns the result of a run and how many seconds its last step took.
async fn measure_health(health: fn(Duration) -> Option<String>) -> (Setup, String, u64) {
    let setup = Setup::new(Behavior {
        health,
        ..Behavior::default()
    })
    .await;
    setup.save(&file_with_address()).await;

    let result = setup.result().await;
    let status = setup.status().await;
    let milliseconds = status["steps"][4]["milliseconds"].as_u64().unwrap();

    (setup, result, milliseconds / 1000)
}

mod slow_jackett {
    use super::*;

    #[tokio::test]
    async fn holds_back_jackui() {
        let setup = Setup::new(Behavior::default()).await;
        setup.system.hold_app_starts();

        setup.save(&file_with_address()).await;
        setup.wait_for_call(START_JACKETT, 1).await;
        // waits because an early start of Postgres or JackUI could still follow
        sleep(Duration::from_millis(50)).await;

        assert_eq!(setup.system.calls().last().unwrap(), START_JACKETT);
        assert_eq!(
            setup.step_states().await,
            ["done", "done", "done", "running", "waiting"]
        );
        setup.system.app_starts.add_permits(3);
        assert_eq!(setup.result().await, FINISHED);
    }
}

mod jackett_not_starting {
    use super::*;

    #[tokio::test]
    async fn fails() {
        for start_app in [
            (|_, _| Ok(false)) as fn(&str, usize) -> io::Result<bool>,
            |_, _| Err(io::ErrorKind::NotFound.into()),
        ] {
            assert_failure(
                Behavior {
                    start_app,
                    ..Behavior::default()
                },
                "start_jackett start_jackett: app_not_started",
                &[START_JACKETT],
            )
            .await;
        }
    }
}

mod postgres_not_starting {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let setup = assert_failure(
            Behavior {
                start_app: |unit, _| Ok(unit != "jacktv-postgres.service"),
                ..Behavior::default()
            },
            "start_jackui start_postgres: app_not_started",
            &[START_JACKETT, START_POSTGRES],
        )
        .await;

        assert_eq!(
            setup.step_states().await,
            ["done", "done", "done", "done", "failed"]
        );
    }
}

mod jackui_not_starting {
    use super::*;

    #[tokio::test]
    async fn fails() {
        assert_failure(
            Behavior {
                start_app: |unit, _| Ok(unit != JACKUI_UNIT),
                ..Behavior::default()
            },
            "start_jackui start_jackui: app_not_started",
            &[START_JACKETT, START_POSTGRES, START_JACKUI],
        )
        .await;
    }
}

mod failed_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn runs_until_apps_stop() {
        let setup = Setup::new(Behavior {
            delay: Duration::from_secs(1),
            start_app: |unit, _| Ok(unit != JACKUI_UNIT),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.wait_for_call(STOP_APPS[2], 1).await;

        let mut status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(
            step_states(&status),
            ["done", "done", "done", "done", "failed"]
        );

        setup.result().await;
        sleep(Duration::from_secs(60)).await;
        let steps = status["steps"].take();
        assert_eq!(setup.status().await["steps"], steps);
    }
}

mod slow_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn finishes() {
        let (setup, result, seconds) = measure_health(|time| {
            let status = if time.as_secs() < 30 { 503 } else { 200 };
            Some(response(status, ""))
        })
        .await;

        assert_eq!(result, FINISHED);
        assert_eq!(seconds, 30);
        setup.wait_for_call(HEALTH, 31).await;
    }
}

mod late_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        let (setup, result, seconds) = measure_health(|time| {
            let status = if time.as_secs() < 121 { 503 } else { 200 };
            Some(response(status, ""))
        })
        .await;

        assert_eq!(result, HEALTH_FAILED);
        assert_eq!(seconds, 120);
        assert!(
            setup
                .system
                .calls()
                .ends_with(&STOP_APPS.map(str::to_owned))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn finishes_before_limit() {
        let (_, result, _) = measure_health(|time| {
            let status = if time.as_secs() < 119 { 503 } else { 200 };
            Some(response(status, ""))
        })
        .await;

        assert_eq!(result, FINISHED);
    }
}

mod silent_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        let (_, result, seconds) = measure_health(|_| None).await;

        assert_eq!(result, HEALTH_FAILED);
        assert_eq!(seconds, 120);
    }

    #[tokio::test(start_paused = true)]
    async fn is_requested_again() {
        let (_, result, _) = measure_health(|time| (time.as_secs() >= 5).then(|| ok(""))).await;

        assert_eq!(result, FINISHED);
    }
}

mod refused_health {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.start_program_with(Settings {
            jackui: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            ..setup.system.settings(setup.server.data_dir.path())
        });

        setup.save(&file_with_address()).await;
        setup.wait_for_call(START_JACKUI, 1).await;

        assert_eq!(setup.result().await, HEALTH_FAILED);
    }
}

mod wrong_health_answer {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        for health in [
            (|_| Some(response(503, ""))) as fn(Duration) -> Option<String>,
            |_| Some(response(404, "")),
            |_| Some(response(302, "")),
            |_| Some("HTTP/1.1 204 No Content\r\n\r\n".to_owned()),
            |_| Some(String::new()),
            |_| Some("HTTP/1.1 200 OK\r\nContent-Le".to_owned()),
        ] {
            let (_, result, _) = measure_health(health).await;

            assert_eq!(result, HEALTH_FAILED);
        }
    }
}

mod endless_health_answer {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn finishes() {
        let (_, result, _) = measure_health(|_| {
            Some("HTTP/1.1 200 OK\r\nContent-Length: 9999999999\r\n\r\nok".to_owned())
        })
        .await;

        assert_eq!(result, FINISHED);
    }
}

mod try_again {
    use super::*;

    #[tokio::test]
    async fn runs_whole_test_again() {
        let setup = assert_failure(
            Behavior {
                start_app: |unit, attempt| Ok(unit != JACKUI_UNIT || attempt > 1),
                ..Behavior::default()
            },
            "start_jackui start_jackui: app_not_started",
            &[START_JACKETT, START_POSTGRES, START_JACKUI],
        )
        .await;
        let first_calls = setup.system.calls().len();

        let answer = setup.server.start_apps(&setup.tokens.admin).await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(answer.body, "");
        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(
            setup.system.calls()[first_calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );
    }

    #[tokio::test]
    async fn clears_results() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(setup.step_states().await, ALL_DONE);
        setup.system.hold_starts();

        setup.server.start_apps(&setup.tokens.admin).await;

        let status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(step_states(&status), STARTING);
        for step in 1..5 {
            assert_eq!(status["steps"][step]["milliseconds"], 0);
        }
    }

    #[tokio::test]
    async fn friend_returns_403() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;
        let calls = setup.system.calls().clone();

        let answer = setup.server.start_apps(&setup.tokens.friend).await;

        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert_eq!(answer.body, "");
        assert_eq!(setup.step_states().await, ALL_DONE);
        assert_eq!(*setup.system.calls(), calls);
    }

    #[tokio::test]
    async fn no_session_returns_401() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let answer = setup.server.start_apps("").await;

        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.body, "");
        assert_eq!(setup.step_states().await, ALL_DONE);
    }

    #[tokio::test]
    async fn no_file_returns_404() {
        let setup = Setup::new(Behavior::default()).await;

        let answer = setup.server.start_apps(&setup.tokens.admin).await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert_eq!(answer.body, "");
        assert_eq!(
            setup.request_status(&setup.tokens.admin).await.status,
            StatusCode::NOT_FOUND
        );
        assert!(setup.system.calls().is_empty());
    }

    #[tokio::test]
    async fn get_returns_405() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;

        let request = Request::get("/api/apps/start")
            .header(
                header::COOKIE,
                format!("{SESSION_COOKIE}={}", setup.tokens.admin),
            )
            .body(Body::empty())
            .unwrap();
        let answer = send(setup.server.app.clone(), request).await;

        assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(setup.step_states().await, ALL_DONE);
    }

    #[tokio::test]
    async fn replaces_running_run() {
        let setup = Setup::new(Behavior::default()).await;
        setup.system.hold_app_starts();
        setup.save(&file_with_address()).await;
        setup.wait_for_call(START_JACKETT, 1).await;

        setup.server.start_apps(&setup.tokens.admin).await;
        setup.wait_for_call(START_JACKETT, 2).await;
        setup.system.app_starts.add_permits(3);

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(
            *setup.system.calls(),
            [&VPN_TEST[..], &[START_JACKETT], &VPN_TEST, &START_APPS].concat()
        );
    }
}

mod try_again_and_new_file_at_once {
    use super::*;

    #[tokio::test]
    async fn finish_1_run() {
        let setup = Setup::new(Behavior::default()).await;
        let new_file = file_with_address().replace("10.0.0.2", "10.0.0.3");
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);

        for _ in 0..20 {
            tokio::join!(
                setup.server.start_apps(&setup.tokens.admin),
                setup.save(&new_file),
                setup.server.start_apps(&setup.tokens.admin),
            );

            assert_eq!(setup.result().await, FINISHED);
            assert_eq!(setup.gluetun_file(), new_file);
            let calls = setup.system.calls().join("\n");
            assert!(calls.ends_with(&[&VPN_TEST[..], &START_APPS].concat().join("\n")));
        }
    }
}

mod new_file_while_apps_stop {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn starts_over() {
        let setup = Setup::new(Behavior {
            delay: Duration::from_secs(1),
            start_app: |unit, attempt| Ok(unit != JACKUI_UNIT || attempt > 1),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;
        setup.wait_for_call(STOP_APPS[0], 1).await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.step_states().await, STARTING);
        assert_eq!(setup.result().await, FINISHED);
        let expected = [
            &VPN_TEST[..],
            &[START_JACKETT, START_POSTGRES, START_JACKUI, STOP_APPS[0]],
            &VPN_TEST,
            &START_APPS,
        ];
        assert_eq!(*setup.system.calls(), expected.concat());
    }
}

mod program_restart_after_failure {
    use super::*;

    #[tokio::test]
    async fn runs_whole_test_again() {
        let mut setup = assert_failure(
            Behavior {
                start_app: |_, attempt| Ok(attempt > 1),
                ..Behavior::default()
            },
            "start_jackett start_jackett: app_not_started",
            &[START_JACKETT],
        )
        .await;

        setup.start_program();

        assert_eq!(setup.status().await["reason"], serde_json::Value::Null);
        setup.wait_for_call(START, 2).await;
    }
}

mod new_file_while_apps_start {
    use super::*;

    #[tokio::test]
    async fn starts_over() {
        // the first run waits for the start of Jackett or for JackUI's response
        for (permits, last_call) in [(0, START_JACKETT), (3, HEALTH)] {
            let setup = Setup::new(Behavior {
                health: |_| None,
                ..Behavior::default()
            })
            .await;
            setup.system.hold_app_starts();
            setup.system.app_starts.add_permits(permits);
            setup.save(&file_with_address()).await;
            setup.wait_for_call(last_call, 1).await;

            setup.system.hold_starts();
            setup.save(&file_with_address()).await;
            setup.wait_for_call(START, 2).await;

            assert_eq!(setup.step_states().await, STARTING);
            assert!(
                setup
                    .system
                    .calls()
                    .ends_with(&[last_call, STOP, START].map(str::to_owned))
            );
            assert_eq!(setup.status().await["status"], "running");
        }
    }
}
