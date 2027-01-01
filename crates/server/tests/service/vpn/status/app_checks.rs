use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use serde_json::json;
use tokio::time::{Instant, sleep};

use super::{
    FINISHED, HEALTH, START, START_APPS, START_JACKETT, START_JACKUI, START_POSTGRES, STOP,
    STOP_APPS, Setup, VPN_TEST, WHOAMI, file_with_address, report::read_report, step_states,
    summarize, vpn_checks::NO_CONNECTION,
};
use crate::vpn::fakes::{Behavior, JACKUI_UNIT, PUBLIC_IP, ok, response};

const JACKETT_UNIT: &str = "jacktv-jackett.service";
const POSTGRES_UNIT: &str = "jacktv-postgres.service";

const CHECK_INTERVAL: Duration = Duration::from_secs(30);
const TEN_MINUTES: Duration = Duration::from_secs(10 * 60);

impl Setup {
    /// Ends a unit and waits for the next check.
    async fn end_until_check(&self, unit: &'static str) {
        self.system.end_unit(unit);
        sleep(CHECK_INTERVAL).await;
    }

    /// Ends Jackett after each start until the run fails.
    async fn crash_until_failed(&self) {
        for _ in 0..4 {
            self.end_until_check(JACKETT_UNIT).await;
        }
        assert_eq!(
            summarize(&self.status().await),
            "start_jackett start_jackett: app_not_started"
        );
    }
}

/// Returns a finished run between 2 checks.
async fn finished() -> Setup {
    finished_with(Behavior::default()).await
}

async fn finished_with(behavior: Behavior) -> Setup {
    let setup = Setup::finished(behavior).await;
    sleep(Duration::from_millis(500)).await;
    setup
}

mod stopped_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn starts_again() {
        for (unit, starts) in [
            (JACKETT_UNIT, &[START_JACKETT][..]),
            (POSTGRES_UNIT, &[START_POSTGRES]),
            (JACKUI_UNIT, &[START_JACKUI, HEALTH]),
        ] {
            let setup = finished().await;
            let calls = setup.system.calls().len();

            setup.end_until_check(unit).await;
            sleep(CHECK_INTERVAL).await;

            assert_eq!(
                setup.system.calls()[calls..],
                [&[WHOAMI], starts, &[WHOAMI]].concat()
            );
            assert_eq!(setup.status().await["status"], FINISHED);
        }
    }
}

mod stopped_postgres_and_jackui {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn start_in_order() {
        let setup = finished().await;
        let calls = setup.system.calls().len();

        setup.system.end_unit(JACKUI_UNIT);
        setup.end_until_check(POSTGRES_UNIT).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_POSTGRES, START_JACKUI, HEALTH]
        );
    }
}

mod all_apps_stopped {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn start_at_same_check() {
        let setup = finished().await;
        let calls = setup.system.calls().len();

        setup.system.end_unit(JACKETT_UNIT);
        setup.system.end_unit(POSTGRES_UNIT);
        setup.end_until_check(JACKUI_UNIT).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [&[WHOAMI], &START_APPS[..]].concat()
        );
        assert_eq!(setup.status().await["status"], FINISHED);
    }
}

mod inactive_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_as_off() {
        let setup = finished_with(Behavior {
            show_unit: |unit| {
                (unit == JACKETT_UNIT).then_some("ActiveState=inactive\nResult=success")
            },
            ..Behavior::default()
        })
        .await;

        sleep(3 * CHECK_INTERVAL).await;
        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(setup.count_calls(START_JACKETT), 4);
        sleep(CHECK_INTERVAL).await;

        let status = setup.status().await;
        assert_eq!(
            summarize(&status),
            "start_jackett start_jackett: app_not_started"
        );
        assert_eq!(
            status["cause"],
            json!({ "type": "not_running", "unit": "jacktv-jackett" })
        );
    }
}

mod activating_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_as_on() {
        let setup = finished_with(Behavior {
            show_unit: |unit| {
                (unit == POSTGRES_UNIT).then_some("ActiveState=activating\nResult=success")
            },
            ..Behavior::default()
        })
        .await;
        let calls = setup.system.calls().len();

        setup.end_until_check(JACKETT_UNIT).await;

        assert_eq!(setup.system.calls()[calls..], [WHOAMI, START_JACKETT]);
    }
}

mod failed_show {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn repeats_at_next_check() {
        let setup = finished().await;
        let calls = setup.system.calls().len();

        setup.system.hide_units(true);
        setup.end_until_check(JACKETT_UNIT).await;
        assert_eq!(setup.system.calls()[calls..], [WHOAMI]);
        setup.system.hide_units(false);
        sleep(CHECK_INTERVAL).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, WHOAMI, START_JACKETT]
        );
        assert_eq!(setup.status().await["status"], FINISHED);
    }
}

mod failed_vpn_check {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn starts_no_app() {
        let setup = finished().await;
        let calls = setup.system.calls().len();

        setup.break_vpn();
        setup.end_until_check(JACKETT_UNIT).await;
        sleep(CHECK_INTERVAL).await;
        assert_eq!(setup.system.calls()[calls..], [WHOAMI, WHOAMI]);
        setup.repair_vpn();
        sleep(CHECK_INTERVAL).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, WHOAMI, WHOAMI, START_JACKETT]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn holds_back_next_app() {
        let setup = finished().await;
        let calls = setup.system.calls().len();
        setup.system.hold_app_starts();
        setup.system.end_unit(JACKUI_UNIT);
        setup.end_until_check(POSTGRES_UNIT).await;

        setup.break_vpn();
        sleep(CHECK_INTERVAL).await;
        setup.system.app_starts.add_permits(2);
        sleep(Duration::from_secs(20)).await;
        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_POSTGRES, WHOAMI]
        );
        setup.repair_vpn();
        sleep(CHECK_INTERVAL).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_POSTGRES, WHOAMI, WHOAMI, START_JACKUI, HEALTH]
        );
    }
}

mod vpn_check_without_answer {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn holds_back_next_app() {
        let setup = finished().await;
        let calls = setup.system.calls().len();
        setup.system.hold_app_starts();
        setup.system.end_unit(JACKUI_UNIT);
        setup.end_until_check(POSTGRES_UNIT).await;

        // lets Postgres start before the next check gets an answer
        setup.system.change_tunnel_answer(None);
        sleep(CHECK_INTERVAL).await;
        setup.system.app_starts.add_permits(2);
        sleep(Duration::from_secs(5)).await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_POSTGRES, WHOAMI]
        );
    }
}

mod vpn_failure_during_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stops_vpn() {
        let setup = finished().await;
        let calls = setup.system.calls().len();
        setup.system.hold_app_starts();
        setup.end_until_check(JACKUI_UNIT).await;

        setup.break_vpn();
        sleep(3 * CHECK_INTERVAL).await;

        assert_eq!(summarize(&setup.status().await), NO_CONNECTION);
        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_JACKUI, WHOAMI, WHOAMI, WHOAMI, STOP]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stops_visible_server_at_once() {
        let setup = finished().await;
        let calls = setup.system.calls().len();
        setup.system.hold_app_starts();
        setup.end_until_check(JACKUI_UNIT).await;

        setup
            .system
            .change_tunnel_answer(Some(ok(&PUBLIC_IP.to_string())));
        sleep(CHECK_INTERVAL).await;

        assert_eq!(
            summarize(&setup.status().await),
            "check_address request_through_vpn: address_not_hidden"
        );
        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, START_JACKUI, WHOAMI, STOP]
        );
    }
}

mod restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_status() {
        let setup = finished().await;
        let status = setup.status().await;
        setup.system.hold_app_starts();

        setup.end_until_check(JACKUI_UNIT).await;
        assert_eq!(setup.count_calls(START_JACKUI), 2);
        assert_eq!(setup.status().await, status);
        setup.system.app_starts.add_permits(1);
        sleep(CHECK_INTERVAL).await;

        assert_eq!(setup.count_calls(HEALTH), 2);
        assert_eq!(setup.status().await, status);
    }
}

mod fourth_stop {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        for (unit, step, states) in [
            (
                JACKETT_UNIT,
                "start_jackett start_jackett",
                ["done", "done", "done", "failed", "waiting"],
            ),
            (
                POSTGRES_UNIT,
                "start_jackui start_postgres",
                ["done", "done", "done", "done", "failed"],
            ),
            (
                JACKUI_UNIT,
                "start_jackui start_jackui",
                ["done", "done", "done", "done", "failed"],
            ),
        ] {
            let setup = finished().await;
            for unit in [JACKETT_UNIT, POSTGRES_UNIT, JACKUI_UNIT] {
                setup.end_until_check(unit).await;
            }
            assert_eq!(setup.status().await["status"], FINISHED);
            let calls = setup.system.calls().len();

            setup.end_until_check(unit).await;

            let status = setup.status().await;
            assert_eq!(summarize(&status), format!("{step}: app_not_started"));
            assert_eq!(step_states(&status), states);
            assert_eq!(
                status["cause"],
                json!({ "type": "exit_code", "unit": unit.trim_end_matches(".service"), "code": 1 })
            );
            assert_eq!(status["next_try_seconds"], 30);
            assert_eq!(
                setup.system.calls()[calls..],
                [&[WHOAMI], &STOP_APPS[..]].concat()
            );
        }
    }
}

mod failed_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        let setup = finished_with(Behavior {
            start_app: |unit, attempt| Ok(unit != JACKUI_UNIT || attempt != 2),
            ..Behavior::default()
        })
        .await;
        let calls = setup.system.calls().len();

        setup.end_until_check(JACKUI_UNIT).await;

        let status = setup.status().await;
        assert_eq!(
            summarize(&status),
            "start_jackui start_jackui: app_not_started"
        );
        assert_eq!(
            status["cause"],
            json!({ "type": "exit_code", "unit": "jacktv-jackui", "code": 1 })
        );
        assert_eq!(
            setup.system.calls()[calls..],
            [&[WHOAMI, START_JACKUI], &STOP_APPS[..]].concat()
        );

        sleep(CHECK_INTERVAL).await;
        assert_eq!(setup.result().await, FINISHED);
    }
}

mod unhealthy_jackui {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails_after_limit() {
        static REQUESTS: AtomicUsize = AtomicUsize::new(0);
        let setup = finished_with(Behavior {
            // only the first start gets healthy
            health: |_| match REQUESTS.fetch_add(1, Ordering::Relaxed) {
                0 => Some(ok("")),
                _ => Some(response(503, "")),
            },
            ..Behavior::default()
        })
        .await;
        let checks = setup.count_calls(WHOAMI);

        setup.end_until_check(JACKUI_UNIT).await;
        sleep(Duration::from_secs(119)).await;
        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(setup.count_calls(WHOAMI), checks + 4);
        sleep(Duration::from_secs(1)).await;

        let status = setup.status().await;
        assert_eq!(
            summarize(&status),
            "start_jackui request_health: app_not_started"
        );
        assert_eq!(
            status["cause"],
            json!({ "type": "http_status", "status": 503, "seconds": 120 })
        );
    }
}

mod old_restarts {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn do_not_count() {
        let setup = finished().await;
        for _ in 0..3 {
            setup.end_until_check(JACKETT_UNIT).await;
        }

        sleep(TEN_MINUTES).await;
        setup.end_until_check(JACKETT_UNIT).await;

        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(setup.count_calls(START_JACKETT), 5);
    }
}

mod restarts_over_10_minutes {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn count_from_their_own_time() {
        let setup = finished().await;
        setup.end_until_check(JACKETT_UNIT).await;
        sleep(TEN_MINUTES - 3 * CHECK_INTERVAL).await;

        // the first restart is too old at the last of these checks
        for _ in 0..3 {
            setup.end_until_check(JACKETT_UNIT).await;
        }
        assert_eq!(setup.status().await["status"], FINISHED);
        setup.end_until_check(JACKETT_UNIT).await;

        assert_eq!(setup.status().await["reason"], "app_not_started");
    }
}

mod crashing_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_longer_after_each_run() {
        let setup = finished().await;

        for seconds in [30, 60, 120, 300, 300] {
            setup.crash_until_failed().await;

            assert_eq!(setup.next_try_seconds().await, seconds);
            sleep(Duration::from_secs(seconds)).await;
            assert_eq!(setup.result().await, FINISHED);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn starts_over_after_10_minutes() {
        let setup = finished().await;
        setup.crash_until_failed().await;
        sleep(CHECK_INTERVAL).await;
        assert_eq!(setup.result().await, FINISHED);

        sleep(TEN_MINUTES + CHECK_INTERVAL).await;
        setup.crash_until_failed().await;

        assert_eq!(setup.next_try_seconds().await, 30);
    }

    // 3 restarts within 10 minutes are allowed, so the run can take longer than that
    #[tokio::test(start_paused = true)]
    async fn waits_longer_after_long_runs() {
        let setup = finished().await;

        for seconds in [30, 60] {
            for _ in 0..4 {
                sleep(5 * CHECK_INTERVAL).await;
                setup.end_until_check(JACKETT_UNIT).await;
            }

            assert_eq!(setup.next_try_seconds().await, seconds);
            sleep(Duration::from_secs(seconds)).await;
            assert_eq!(setup.result().await, FINISHED);
        }
    }
}

mod crashing_app_after_failed_runs {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_longer() {
        let setup = Setup::stopped(Behavior::default()).await;
        sleep(Duration::from_millis(30_500)).await;
        assert_eq!(setup.next_try_seconds().await, 60);

        setup.repair_vpn();
        sleep(Duration::from_secs(60)).await;
        assert_eq!(setup.result().await, FINISHED);
        setup.crash_until_failed().await;

        assert_eq!(setup.next_try_seconds().await, 120);
    }
}

mod vpn_failure_after_crashing_app {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn starts_over() {
        let setup = finished().await;
        setup.crash_until_failed().await;
        sleep(CHECK_INTERVAL).await;
        assert_eq!(setup.result().await, FINISHED);

        setup.break_vpn();
        setup.wait_until_failed().await;

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.next_try_seconds().await, 30);
    }
}

mod slow_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn does_not_count_as_running() {
        let setup = finished_with(Behavior {
            health: |since_start| {
                Some(if since_start < Duration::from_secs(100) {
                    response(503, "")
                } else {
                    ok("")
                })
            },
            ..Behavior::default()
        })
        .await;
        setup.crash_until_failed().await;
        sleep(Duration::from_secs(30 + 100)).await;
        assert_eq!(setup.result().await, FINISHED);

        setup.end_until_check(JACKUI_UNIT).await;
        // JackUI has only run for 500 seconds at the last check
        sleep(TEN_MINUTES).await;
        setup.crash_until_failed().await;

        assert_eq!(setup.next_try_seconds().await, 60);
    }
}

mod try_again_during_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_restart() {
        let setup = finished().await;
        setup.system.hold_app_starts();
        setup.end_until_check(JACKUI_UNIT).await;
        let calls = setup.system.calls().len();

        setup.server.start_apps(&setup.tokens.admin).await;
        setup.wait_for_call(START, 2).await;
        setup.system.app_starts.add_permits(3);

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(
            setup.system.calls()[calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );
    }
}

mod new_file_during_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_restart() {
        let setup = finished().await;
        setup.system.hold_app_starts();
        setup.end_until_check(JACKUI_UNIT).await;
        assert_eq!(setup.count_calls(START_JACKUI), 2);
        let start = Instant::now();
        let calls = setup.system.calls().len();

        setup.save(&file_with_address()).await;
        setup.wait_for_call(START, 2).await;
        setup.system.app_starts.add_permits(3);
        assert_eq!(setup.result().await, FINISHED);

        assert_eq!(start.elapsed().as_secs(), 0);
        assert_eq!(
            setup.system.calls()[calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );
    }
}

mod report_after_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn has_log_of_last_start() {
        let setup = finished_with(Behavior {
            start_app: |unit, attempt| Ok(unit != JACKUI_UNIT || attempt != 3),
            ..Behavior::default()
        })
        .await;
        setup.end_until_check(JACKUI_UNIT).await;
        let log = setup.server.data_dir.path().join("logs/jacktv-jackui.log");
        fs::write(log, "end of second start").unwrap();
        // the clock of the file system can be some milliseconds late
        std::thread::sleep(Duration::from_millis(20));

        setup.end_until_check(JACKUI_UNIT).await;

        let report = read_report(&setup).await;
        assert!(
            report.ends_with("log of jacktv-jackui:\nno log from this run\n"),
            "{report}"
        );
    }
}
