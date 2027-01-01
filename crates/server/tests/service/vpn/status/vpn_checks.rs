use std::{
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use axum::http::StatusCode;
use serde_json::{Value, json};
use server::FINISHED_FILE;
use tokio::time::{Instant, sleep, sleep_until};

use super::{
    FINISHED, START, START_APPS, START_JACKETT, STARTING, STOP, STOP_APPS, Setup, VPN_TEST, WHOAMI,
    file_with_address, step_states, summarize,
};
use crate::{
    mode,
    vpn::fakes::{Behavior, PROXY_ERROR, PUBLIC_IP, VPN_ADDRESS, ok, response},
};

pub(super) const NO_CONNECTION: &str = "check_address request_through_vpn: no_connection";

impl Setup {
    pub(super) async fn finished(behavior: Behavior) -> Self {
        let setup = Self::new(behavior).await;
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        setup
    }

    /// Waits until the checks have stopped the apps. All runs fail from then on.
    pub(super) async fn stopped(behavior: Behavior) -> Self {
        let setup = Self::finished(behavior).await;
        setup.break_vpn();
        setup.wait_until_failed().await;
        setup
    }

    /// Lets each request through the VPN fail at once.
    pub(super) fn break_vpn(&self) {
        self.system
            .change_tunnel_answer(Some(response(500, PROXY_ERROR)));
    }

    pub(super) fn repair_vpn(&self) {
        self.system.change_tunnel_answer(Some(ok(VPN_ADDRESS)));
    }

    pub(super) async fn wait_until_failed(&self) {
        // skips most of the 3 checks because `wait_for` reads the status every 5 ms
        sleep(Duration::from_secs(85)).await;
        super::wait_for(async || (self.status().await["status"] == "failed").then_some(())).await;
    }

    pub(super) async fn next_try_seconds(&self) -> Value {
        self.status().await["next_try_seconds"].clone()
    }

    pub(super) fn count_calls(&self, call: &str) -> usize {
        let calls = self.system.calls();
        calls.iter().filter(|name| *name == call).count()
    }

    fn finished_file(&self) -> PathBuf {
        self.server.data_dir.path().join(FINISHED_FILE)
    }
}

mod three_failed_checks {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stop_apps() {
        let setup = Setup::finished(Behavior::default()).await;

        setup.system.change_tunnel_answer(None);
        sleep(Duration::from_secs(99)).await;
        assert_eq!(setup.status().await["status"], FINISHED);
        sleep(Duration::from_secs(2)).await;

        let status = setup.status().await;
        assert_eq!(summarize(&status), NO_CONNECTION);
        assert_eq!(
            status["cause"],
            json!({ "type": "no_answer", "seconds": 10 })
        );
        assert_eq!(
            step_states(&status),
            ["done", "failed", "waiting", "waiting", "waiting"]
        );
        assert_eq!(setup.system.calls().last().unwrap(), STOP);
    }

    #[tokio::test(start_paused = true)]
    async fn never_stop_tunnel() {
        let setup = Setup::finished(Behavior::default()).await;
        let calls = setup.system.calls().len();

        setup.break_vpn();
        setup.wait_until_failed().await;

        assert_eq!(
            setup.system.calls()[calls..],
            [WHOAMI, WHOAMI, WHOAMI, STOP]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn run_until_vpn_stops() {
        let setup = Setup::finished(Behavior {
            delay: Duration::from_secs(1),
            ..Behavior::default()
        })
        .await;

        setup.break_vpn();
        setup.wait_for_call(STOP, 2).await;

        let status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(status["steps"][1]["state"], "failed");
    }
}

mod invalid_answers {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stop_apps() {
        for (answer, cause) in [
            (response(500, PROXY_ERROR), "http_status"),
            (ok("<!doctype html>"), "invalid_answer"),
            (String::new(), "connection_failed"),
        ] {
            let setup = Setup::finished(Behavior::default()).await;

            setup.system.change_tunnel_answer(Some(answer));
            sleep(Duration::from_secs(91)).await;

            let status = setup.status().await;
            assert_eq!(summarize(&status), NO_CONNECTION);
            assert_eq!(status["cause"]["type"], cause);
        }
    }
}

mod ended_vpn_unit {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn is_cause() {
        let setup = Setup::stopped(Behavior {
            show_unit: |_| {
                Some("ActiveState=failed\nResult=exit-code\nExecMainCode=1\nExecMainStatus=137\n")
            },
            ..Behavior::default()
        })
        .await;

        assert_eq!(
            setup.status().await["cause"],
            json!({ "type": "exit_code", "unit": "jacktv-vpn", "code": 137 })
        );
    }
}

mod two_failed_checks {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keep_apps() {
        let setup = Setup::finished(Behavior::default()).await;
        let calls = setup.system.calls().len();

        for _ in 0..3 {
            setup.break_vpn();
            sleep(Duration::from_secs(65)).await;
            setup.repair_vpn();
            sleep(Duration::from_secs(26)).await;
        }

        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(setup.system.calls()[calls..], [WHOAMI; 9]);
    }
}

mod own_address {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stops_apps_at_once() {
        let setup = Setup::finished(Behavior::default()).await;
        let calls = setup.system.calls().len();

        setup
            .system
            .change_tunnel_answer(Some(ok(&PUBLIC_IP.to_string())));
        sleep(Duration::from_secs(31)).await;

        assert_eq!(
            summarize(&setup.status().await),
            "check_address request_through_vpn: address_not_hidden"
        );
        assert_eq!(setup.system.calls()[calls..], [WHOAMI, STOP]);
    }
}

mod stopped_apps {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn wait_longer_after_each_run() {
        let setup = Setup::stopped(Behavior::default()).await;

        for (runs, seconds) in (1..).zip([30, 60, 120, 300, 300]) {
            let failed_at = Instant::now();
            assert_eq!(setup.next_try_seconds().await, seconds);

            sleep_until(failed_at + Duration::from_secs(seconds - 1)).await;
            assert_eq!(setup.count_calls(START), runs);
            setup.wait_for_call(START, runs + 1).await;
            assert_eq!(setup.result().await, NO_CONNECTION);

            assert_eq!(failed_at.elapsed().as_secs(), seconds);
        }
        assert_eq!(setup.count_calls(START_JACKETT), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn start_after_passed_test() {
        let setup = Setup::stopped(Behavior::default()).await;
        sleep(Duration::from_secs(31)).await;
        assert_eq!(setup.next_try_seconds().await, 59);
        let calls = setup.system.calls().len();

        setup.repair_vpn();
        sleep(Duration::from_secs(60)).await;

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(
            setup.system.calls()[calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );

        // checks the VPN again and starts over with the shortest wait
        setup.break_vpn();
        setup.wait_until_failed().await;
        assert_eq!(setup.next_try_seconds().await, 30);
    }

    #[tokio::test(start_paused = true)]
    async fn repeat_after_failed_app() {
        let setup = Setup::stopped(Behavior {
            start_app: |unit, attempt| Ok(unit != "jacktv-jackett.service" || attempt != 2),
            ..Behavior::default()
        })
        .await;

        setup.repair_vpn();
        sleep(Duration::from_secs(31)).await;
        let status = setup.status().await;
        assert_eq!(status["reason"], "app_not_started");
        assert_eq!(status["next_try_seconds"], 59);
        sleep(Duration::from_secs(60)).await;

        assert_eq!(setup.result().await, FINISHED);
    }
}

mod next_try {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_down() {
        let setup = Setup::stopped(Behavior::default()).await;

        assert_eq!(setup.next_try_seconds().await, 30);
        sleep(Duration::from_secs(10)).await;
        assert_eq!(setup.next_try_seconds().await, 20);
    }

    #[tokio::test]
    async fn is_only_shown_after_failure() {
        let setup = Setup::finished(Behavior::default()).await;
        let finished = setup.status().await;
        setup.system.hold_starts();
        setup.save(&file_with_address()).await;
        let running = setup.status().await;

        for status in [finished, running] {
            assert!(status.get("next_try_seconds").is_none(), "{status}");
        }
    }
}

mod finished_before {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stays_true_until_new_file() {
        let mut setup = Setup::stopped(Behavior::default()).await;
        assert_eq!(setup.status().await["finished_before"], true);

        setup.system.hold_starts();
        setup.start_program();
        let status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(status["finished_before"], true);

        setup.save(&file_with_address()).await;
        let status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(status["finished_before"], false);
    }
}

mod first_setup {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn runs_once() {
        let setup = Setup::new(Behavior::default()).await;
        setup.break_vpn();
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, NO_CONNECTION);

        let status = setup.status().await;
        assert_eq!(status.get("next_try_seconds"), Some(&Value::Null));
        sleep(Duration::from_secs(600)).await;

        assert_eq!(setup.count_calls(START), 1);
        assert!(!setup.finished_file().exists());
    }
}

mod finished_file {
    use super::*;

    #[tokio::test]
    async fn is_private() {
        let setup = Setup::finished(Behavior::default()).await;

        assert_eq!(mode(&setup.finished_file()), 0o600);
        assert_eq!(fs::read(setup.finished_file()).unwrap(), b"");
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_after_program_restart() {
        let mut setup = Setup::finished(Behavior::default()).await;
        setup.break_vpn();

        setup.start_program();
        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.next_try_seconds().await, 30);
        setup.repair_vpn();
        sleep(Duration::from_secs(31)).await;

        assert_eq!(setup.result().await, FINISHED);
    }

    #[tokio::test]
    async fn is_removed_by_new_file() {
        let setup = Setup::finished(Behavior::default()).await;
        setup.break_vpn();

        setup.save(&file_with_address()).await;
        assert!(!setup.finished_file().exists());

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.next_try_seconds().await, Value::Null);
    }

    #[tokio::test]
    async fn stays_after_failed_save() {
        let setup = Setup::finished(Behavior::default()).await;
        // a folder can't be replaced by the temporary file, not even by root
        fs::create_dir(setup.server.temporary_vpn_file()).unwrap();

        let answer = setup
            .server
            .save_vpn_file(&setup.tokens.admin, file_with_address())
            .await;

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(setup.finished_file().exists());
    }
}

mod missing_finished_file {
    use super::*;

    #[tokio::test]
    async fn runs_once_after_program_restart() {
        let mut setup = Setup::finished(Behavior::default()).await;
        fs::remove_file(setup.finished_file()).unwrap();
        setup.break_vpn();

        setup.start_program();

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.next_try_seconds().await, Value::Null);
    }
}

mod unreadable_finished_file {
    use super::*;

    #[tokio::test]
    async fn still_repeats_after_program_restart() {
        let mut setup = Setup::finished(Behavior::default()).await;
        fs::remove_file(setup.finished_file()).unwrap();
        // a link to itself can't be read, not even by root
        symlink(FINISHED_FILE, setup.finished_file()).unwrap();
        setup.break_vpn();

        setup.start_program();

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.next_try_seconds().await, 30);
    }
}

mod unwritable_finished_file {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn still_repeats() {
        let setup = Setup::new(Behavior::default()).await;
        fs::create_dir(setup.finished_file().with_added_extension("new")).unwrap();

        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        assert!(!setup.finished_file().exists());

        setup.break_vpn();
        setup.wait_until_failed().await;
        assert_eq!(setup.next_try_seconds().await, 30);
    }
}

mod unremovable_finished_file {
    use super::*;

    #[tokio::test]
    async fn keeps_vpn_file() {
        let setup = Setup::finished(Behavior::default()).await;
        fs::remove_file(setup.finished_file()).unwrap();
        fs::create_dir(setup.finished_file()).unwrap();
        let new_file = file_with_address().replace("10.0.0.2", "10.0.0.3");

        let answer = setup
            .server
            .save_vpn_file(&setup.tokens.admin, new_file)
            .await;

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            fs::read_to_string(setup.server.vpn_file()).unwrap(),
            file_with_address()
        );
    }
}

mod new_file_while_waiting {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_next_try() {
        let setup = Setup::stopped(Behavior::default()).await;
        setup.repair_vpn();
        let start = Instant::now();

        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(start.elapsed().as_secs(), 0);
        sleep(Duration::from_secs(60)).await;

        assert_eq!(setup.count_calls(START), 2);
    }
}

mod new_file_while_checking {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_check() {
        let setup = Setup::finished(Behavior::default()).await;
        setup.system.change_tunnel_answer(None);
        // the third check has started and doesn't have an answer yet
        sleep(Duration::from_secs(95)).await;
        setup.repair_vpn();
        let calls = setup.system.calls().len();

        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        sleep(Duration::from_secs(20)).await;

        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(
            setup.system.calls()[calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );
    }
}

mod try_again_while_waiting {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_next_try() {
        let setup = Setup::stopped(Behavior::default()).await;
        sleep(Duration::from_secs(31)).await;
        assert_eq!(setup.next_try_seconds().await, 59);

        let answer = setup.server.start_apps(&setup.tokens.admin).await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.count_calls(START), 3);
        assert_eq!(setup.next_try_seconds().await, 30);
    }
}

mod new_file_while_stopping {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn replaces_stop() {
        let setup = Setup::finished(Behavior {
            delay: Duration::from_secs(1),
            ..Behavior::default()
        })
        .await;
        setup.break_vpn();
        setup.wait_for_call(STOP, 2).await;
        setup.repair_vpn();
        let calls = setup.system.calls().len();

        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, FINISHED);
        sleep(Duration::from_secs(29)).await;

        assert_eq!(setup.status().await["status"], FINISHED);
        assert_eq!(
            setup.system.calls()[calls..],
            [&VPN_TEST[..], &START_APPS].concat()
        );
    }
}

mod two_new_files_while_waiting {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn finish_one_run() {
        let setup = Setup::stopped(Behavior::default()).await;
        setup.repair_vpn();

        let file = file_with_address();
        tokio::join!(setup.save(&file), setup.save(&file));
        assert_eq!(setup.result().await, FINISHED);
        let starts = setup.count_calls(START);
        sleep(Duration::from_secs(60)).await;

        assert_eq!(setup.count_calls(START), starts);
        assert_eq!(setup.count_calls(START_JACKETT), 2);
        assert!(setup.finished_file().exists());
    }
}

mod wrong_file_while_waiting {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_next_try() {
        let setup = Setup::stopped(Behavior::default()).await;
        sleep(Duration::from_secs(10)).await;

        let answer = setup
            .server
            .save_vpn_file(&setup.tokens.admin, "[Interface]\n".to_owned())
            .await;

        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(setup.next_try_seconds().await, 20);
        assert!(setup.finished_file().exists());
    }
}

mod failed_vpn_stop {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stops_each_app() {
        static STOPS: AtomicUsize = AtomicUsize::new(0);
        let setup = Setup::finished(Behavior {
            // only the stop at the start of the setup works
            stop: || Ok(STOPS.fetch_add(1, Ordering::Relaxed) == 0),
            ..Behavior::default()
        })
        .await;

        setup.break_vpn();
        setup.wait_until_failed().await;

        assert!(setup.system.calls().ends_with(&[
            STOP.to_owned(),
            STOP_APPS[0].to_owned(),
            STOP_APPS[1].to_owned(),
            STOP_APPS[2].to_owned(),
        ]));
        assert_eq!(setup.next_try_seconds().await, 30);
    }
}

mod repeated_run {
    use super::*;
    use crate::vpn::status::report::request_report;

    #[tokio::test(start_paused = true)]
    async fn replaces_status_and_report() {
        let setup = Setup::stopped(Behavior::default()).await;
        let report = request_report(&setup, &setup.tokens.admin).await;
        assert!(report.body.contains("failed step: check_address\n"));

        setup.system.hold_starts();
        setup.wait_for_call(START, 2).await;

        let status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(step_states(&status), STARTING);
        let report = request_report(&setup, &setup.tokens.admin).await;
        assert_eq!(report.status, StatusCode::NOT_FOUND);
    }
}

mod failed_app_after_program_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn repeats() {
        let mut setup = Setup::finished(Behavior {
            start_app: |unit, attempt| Ok(unit != "jacktv-jackett.service" || attempt != 2),
            ..Behavior::default()
        })
        .await;

        setup.start_program();
        setup.result().await;
        assert_eq!(setup.status().await["reason"], "app_not_started");
        assert_eq!(setup.next_try_seconds().await, 30);
        sleep(Duration::from_secs(31)).await;

        assert_eq!(setup.result().await, FINISHED);
    }
}
