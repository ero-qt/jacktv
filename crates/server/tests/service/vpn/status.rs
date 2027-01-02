mod app_checks;
mod apps;
mod causes;
mod control_server;
mod file_name;
mod report;
mod server_name;
mod vpn_checks;
mod whoami;

use std::{fs, io, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use server::{GLUETUN_FILE, Settings};
use tokio::time::{sleep, timeout};

use super::{
    FILE, Tokens,
    fakes::{Behavior, CONTROL_KEY, FakeSystem, VPN_ADDRESS, ok},
};
use crate::{Answer, SESSION_COOKIE, Server, send};

const START: &str = "start jacktv-vpn.service";
const STOP: &str = "stop jacktv-vpn.service";
const WHOAMI: &str = "GET http://192.0.2.1/whoami HTTP/1.1";
const PUT_STOPPED: &str = r#"PUT {"status":"stopped"}"#;
const PUT_RUNNING: &str = r#"PUT {"status":"running"}"#;

const VPN_TEST: [&str; 7] = [
    STOP,
    START,
    WHOAMI,
    PUT_STOPPED,
    WHOAMI,
    PUT_RUNNING,
    WHOAMI,
];
const START_JACKETT: &str = "start jacktv-jackett.service";
const START_POSTGRES: &str = "start jacktv-postgres.service";
const START_JACKUI: &str = "start jacktv-jackui.service";
const HEALTH: &str = "GET /healthz HTTP/1.1";
const START_APPS: [&str; 4] = [START_JACKETT, START_POSTGRES, START_JACKUI, HEALTH];
const STOP_APPS: [&str; 3] = [
    "stop jacktv-jackui.service",
    "stop jacktv-postgres.service",
    "stop jacktv-jackett.service",
];

const STARTING: [&str; 5] = ["running", "waiting", "waiting", "waiting", "waiting"];
const FINISHED: &str = "finished";
const START_FAILED: &str = "start_gluetun start_unit: no_connection";
const SERVER_NOT_FOUND: &str = "start_gluetun look_up_server: server_not_found";
const NO_PUBLIC_IP: &str = "start_gluetun null: no_public_ip";
const INTERNAL: &str = "start_gluetun null: internal";

struct Setup {
    server: Server,
    tokens: Tokens,
    system: FakeSystem,
}

impl Setup {
    async fn new(behavior: Behavior) -> Self {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let system = FakeSystem::start(behavior).await;
        let vpn_env = format!(
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={{\"auth\":\"apikey\",\"apikey\":\"{CONTROL_KEY}\"}}\n"
        );
        for (file, content) in [
            ("vpn.env", vpn_env.as_str()),
            ("postgres.env", "POSTGRES_PASSWORD=database password\n"),
            ("jackui.env", "JACKUI_ADMIN_PASSWORD=admin-password\n"),
            ("jackett_api_key.txt", "0123456789abcdef"),
        ] {
            fs::write(server.data_dir.path().join(file), content).unwrap();
        }

        let mut setup = Self {
            server,
            tokens,
            system,
        };
        setup.start_program();
        setup
    }

    /// Starts over without a file. The accounts stay because it takes long to hash passwords.
    async fn reset(&mut self, behavior: Behavior) {
        if self.server.vpn_dir().exists() {
            fs::remove_dir_all(self.server.vpn_dir()).unwrap();
        }
        self.system = FakeSystem::start(behavior).await;
        self.start_program();
    }

    fn start_program(&mut self) {
        self.start_program_with(self.system.settings(self.server.data_dir.path()));
    }

    fn start_program_with(&mut self, settings: Settings) {
        self.server.app = server::app(settings, self.system.clone());
    }

    async fn save(&self, file: &str) {
        let answer = self
            .server
            .save_vpn_file(&self.tokens.admin, file.to_owned())
            .await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }

    async fn request_status(&self, token: &str) -> Answer {
        let answer = self.server.show_vpn_status(token).await;
        for secret in [CONTROL_KEY, "private+key"] {
            assert!(!answer.body.contains(secret), "{}", answer.body);
        }
        answer
    }

    async fn status(&self) -> Value {
        let answer = self.request_status(&self.tokens.admin).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        serde_json::from_str(&answer.body).unwrap()
    }

    async fn step_states(&self) -> [String; 5] {
        step_states(&self.status().await)
    }

    /// Waits until the run ends and returns the summary of the last status.
    async fn result(&self) -> String {
        wait_for(async || {
            let status = self.status().await;
            (status["status"] != "running").then(|| summarize(&status))
        })
        .await
    }

    async fn wait_for_call(&self, call: &str, count: usize) {
        wait_for(async || {
            let calls = self.system.calls();
            let matching_calls = calls.iter().filter(|name| *name == call);
            (matching_calls.count() == count).then_some(())
        })
        .await;
    }

    fn gluetun_file(&self) -> String {
        fs::read_to_string(self.server.data_dir.path().join(GLUETUN_FILE)).unwrap()
    }

    /// Checks that the run ended with a stop of the VPN before it started an app.
    fn assert_stopped(&self) {
        let calls = self.system.calls();
        assert_eq!(calls.last().unwrap(), STOP);
        for call in START_APPS {
            assert!(!calls.iter().any(|name| name == call), "{call}");
        }
    }
}

fn step_states(status: &Value) -> [String; 5] {
    [0, 1, 2, 3, 4].map(|step| {
        let state = &status["steps"][step]["state"];
        state.as_str().unwrap().to_owned()
    })
}

/// Returns `finished` or the current step with its action. A failed run also has its reason.
fn summarize(status: &Value) -> String {
    if status["status"] == FINISHED {
        return FINISHED.to_owned();
    }

    let step = status["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["state"] == status["status"])
        .unwrap();
    let name = step["name"].as_str().unwrap();
    let action = step["action"].as_str().unwrap_or("null");

    match status["reason"].as_str() {
        Some(reason) => format!("{name} {action}: {reason}"),
        None => format!("{name} {action}"),
    }
}

async fn wait_for<T>(condition: impl AsyncFn() -> Option<T>) -> T {
    let wait = async {
        loop {
            if let Some(value) = condition().await {
                return value;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };

    // longer than `JACKUI_START_LIMIT`
    timeout(Duration::from_secs(200), wait).await.unwrap()
}

fn file_with_address() -> String {
    FILE.replace("vpn.example.com", "203.0.113.9")
}

async fn assert_failure(behaviors: impl IntoIterator<Item = Behavior>, failure: &str) {
    let mut setup = Setup::new(Behavior::default()).await;

    for behavior in behaviors {
        setup.reset(behavior).await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, failure);
        setup.assert_stopped();
    }
}

mod vpn_passed {
    use super::*;

    #[tokio::test]
    async fn starts_apps() {
        let setup = Setup::new(Behavior::default()).await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(*setup.system.calls(), [&VPN_TEST[..], &START_APPS].concat());
    }

    #[tokio::test]
    async fn shows_all_steps() {
        let setup = Setup::new(Behavior::default()).await;

        setup.save(FILE).await;
        setup.result().await;

        let mut status = setup.status().await;
        for step in status["steps"].as_array_mut().unwrap() {
            let milliseconds = step.as_object_mut().unwrap().remove("milliseconds");
            assert!(milliseconds.unwrap().is_u64());
        }
        assert_eq!(
            status,
            json!({
                "status": "finished",
                "finished_before": true,
                "file_name": null,
                "server": "vpn.example.com",
                "public_ip": "192.0.2.1",
                "vpn_address": "198.51.100.7",
                "steps": [
                    { "name": "start_gluetun", "state": "done", "action": null },
                    { "name": "check_address", "state": "done", "action": null },
                    { "name": "check_kill_switch", "state": "done", "action": null },
                    { "name": "start_jackett", "state": "done", "action": null },
                    { "name": "start_jackui", "state": "done", "action": null },
                ],
            })
        );
    }
}

mod no_file {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let setup = Setup::new(Behavior::default()).await;

        let answer = setup.request_status(&setup.tokens.admin).await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(answer.body, "");
        assert!(setup.system.calls().is_empty());
    }
}

mod friend {
    use super::*;

    #[tokio::test]
    async fn returns_403() {
        let setup = Setup::new(Behavior::default()).await;
        let before = setup.request_status(&setup.tokens.friend).await;
        setup.save(&file_with_address()).await;
        let during = setup.request_status(&setup.tokens.friend).await;
        setup.result().await;
        let after = setup.request_status(&setup.tokens.friend).await;

        for answer in [before, during, after] {
            assert_eq!(answer.status, StatusCode::FORBIDDEN);
            assert_eq!(answer.body, "");
        }
    }
}

mod no_session {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;

        let answer = setup.request_status("").await;

        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.body, "");
    }
}

mod running_test {
    use super::*;

    const DELAY: Duration = Duration::from_secs(1);

    /// Collects each different summary until the test ends.
    async fn collect_summaries(file: &str) -> Vec<String> {
        let setup = Setup::new(Behavior {
            delay: DELAY,
            ..Behavior::default()
        })
        .await;
        setup.save(file).await;

        let mut summaries = Vec::new();
        while summaries.last().is_none_or(|last| last != FINISHED) {
            let summary = summarize(&setup.status().await);
            // the worker may not have started its first action after the save
            if summary != "start_gluetun null" && summaries.last() != Some(&summary) {
                summaries.push(summary);
            }
            sleep(Duration::from_millis(5)).await;
        }
        summaries
    }

    #[tokio::test(start_paused = true)]
    async fn shows_each_action() {
        assert_eq!(
            collect_summaries(FILE).await,
            [
                "start_gluetun look_up_server",
                "start_gluetun stop_unit",
                "start_gluetun start_unit",
                "check_address request_through_vpn",
                "check_kill_switch stop_tunnel",
                "check_kill_switch request_without_tunnel",
                "check_kill_switch start_tunnel",
                "check_kill_switch request_through_vpn",
                "start_jackett start_jackett",
                "start_jackui start_postgres",
                "start_jackui start_jackui",
                "start_jackui request_health",
                FINISHED,
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn looks_up_no_address() {
        let summaries = collect_summaries(&file_with_address()).await;

        assert_eq!(summaries[0], "start_gluetun stop_unit");
    }

    #[tokio::test(start_paused = true)]
    async fn measures_steps() {
        let setup = Setup::new(Behavior {
            delay: DELAY,
            ..Behavior::default()
        })
        .await;
        let seconds = async || {
            let status = setup.status().await;
            [0, 1, 2, 3, 4]
                .map(|step| status["steps"][step]["milliseconds"].as_u64().unwrap() / 1000)
        };

        setup.save(FILE).await;
        setup.wait_for_call(START, 1).await;
        assert_eq!(setup.step_states().await, STARTING);
        assert_eq!(seconds().await, [2, 0, 0, 0, 0]);

        setup.result().await;
        sleep(Duration::from_secs(60)).await;
        assert_eq!(seconds().await, [3, 1, 4, 1, 3]);
    }

    #[tokio::test]
    async fn shows_known_values() {
        let setup = Setup::new(Behavior {
            before_stop: None,
            ..Behavior::default()
        })
        .await;

        setup.save(FILE).await;
        setup.wait_for_call(WHOAMI, 1).await;

        let status = setup.status().await;
        assert_eq!(status["server"], "vpn.example.com");
        assert_eq!(status["public_ip"], "192.0.2.1");
        assert_eq!(status["vpn_address"], Value::Null);
        assert_eq!(
            step_states(&status),
            ["done", "running", "waiting", "waiting", "waiting"]
        );
    }
}

mod unit_not_starting {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;

        for start in [(|| Ok(false)) as fn() -> io::Result<bool>, || {
            Err(io::ErrorKind::NotFound.into())
        }] {
            setup
                .reset(Behavior {
                    start,
                    ..Behavior::default()
                })
                .await;

            setup.save(&file_with_address()).await;

            assert_eq!(setup.result().await, START_FAILED);
            assert_eq!(*setup.system.calls(), [STOP, START, STOP]);
        }
    }
}

mod unit_not_stopping {
    use super::*;

    // the VPN and the apps could still run with an older file
    #[tokio::test]
    async fn stops_apps() {
        let mut setup = Setup::new(Behavior::default()).await;

        for stop in [(|| Ok(false)) as fn() -> io::Result<bool>, || {
            Err(io::ErrorKind::NotFound.into())
        }] {
            setup
                .reset(Behavior {
                    stop,
                    ..Behavior::default()
                })
                .await;

            setup.save(&file_with_address()).await;

            assert_eq!(
                setup.result().await,
                "start_gluetun stop_unit: no_connection"
            );
            assert_eq!(
                *setup.system.calls(),
                [&[STOP, STOP][..], &STOP_APPS].concat()
            );
        }
    }
}

mod missing_public_ip {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.start_program_with(Settings {
            public_ip: None,
            ..setup.system.settings(setup.server.data_dir.path())
        });

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, NO_PUBLIC_IP);
        assert_eq!(*setup.system.calls(), [STOP]);
    }
}

mod new_file_while_running {
    use super::*;

    #[tokio::test]
    async fn starts_over() {
        let setup = Setup::new(Behavior::default()).await;
        let new_file = file_with_address().replace("10.0.0.2", "10.0.0.3");
        setup.system.hold_starts();
        setup.save(&file_with_address()).await;
        setup.wait_for_call(START, 1).await;

        setup.save(&new_file).await;
        assert_eq!(setup.step_states().await, STARTING);
        setup.wait_for_call(START, 2).await;
        setup.system.starts.add_permits(2);

        assert_eq!(setup.result().await, FINISHED);
        assert_eq!(setup.gluetun_file(), new_file);
        assert_eq!(
            *setup.system.calls(),
            [&[STOP, START], &VPN_TEST[..], &START_APPS].concat()
        );
    }
}

mod new_file_while_testing {
    use super::*;

    #[tokio::test]
    async fn starts_over() {
        let mut setup = Setup::new(Behavior::default()).await;

        // the first test waits for the proxy's response, once before the tunnel stops and once
        // while it's stopped
        for (before_stop, last_call, states) in [
            (
                None,
                WHOAMI,
                ["done", "running", "waiting", "waiting", "waiting"],
            ),
            (
                Some(ok(VPN_ADDRESS)),
                PUT_STOPPED,
                ["done", "done", "running", "waiting", "waiting"],
            ),
        ] {
            setup
                .reset(Behavior {
                    before_stop,
                    without_tunnel: None,
                    ..Behavior::default()
                })
                .await;
            setup.save(&file_with_address()).await;
            setup.wait_for_call(last_call, 1).await;
            assert_eq!(setup.step_states().await, states);

            setup.system.hold_starts();
            setup.save(&file_with_address()).await;
            setup.wait_for_call(START, 2).await;

            assert_eq!(setup.step_states().await, STARTING);
            assert!(
                setup
                    .system
                    .calls()
                    .ends_with(&[STOP, START].map(str::to_owned))
            );
        }
    }
}

mod new_files_at_once {
    use super::*;

    #[tokio::test]
    async fn use_last_file() {
        let setup = Setup::new(Behavior::default()).await;
        let files = ["10.0.0.3", "10.0.0.4", "10.0.0.5"]
            .map(|address| file_with_address().replace("10.0.0.2", address));

        for _ in 0..20 {
            tokio::join!(
                setup.save(&files[0]),
                setup.save(&files[1]),
                setup.save(&files[2]),
            );

            assert_eq!(setup.result().await, FINISHED);
            let saved = fs::read_to_string(setup.server.vpn_file()).unwrap();
            assert_eq!(setup.gluetun_file(), saved);
        }
    }
}

mod blocked_gluetun_file {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let setup = Setup::new(Behavior::default()).await;
        let blocked_file = format!("{GLUETUN_FILE}.new");
        fs::create_dir_all(setup.server.data_dir.path().join(blocked_file)).unwrap();

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, INTERNAL);
        assert_eq!(*setup.system.calls(), [STOP]);
    }
}

mod old_gluetun_file {
    use super::*;

    // Gluetun would connect with it if the unit is started by hand
    #[tokio::test]
    async fn is_removed_on_failure() {
        let mut setup = Setup::new(Behavior::default()).await;
        let data_dir = setup.server.data_dir.path().to_owned();
        let without_public_ip = Settings {
            public_ip: None,
            ..setup.system.settings(&data_dir)
        };

        let old_file = data_dir.join(GLUETUN_FILE);
        fs::create_dir(setup.server.vpn_dir()).unwrap();
        fs::write(&old_file, "old file").unwrap();
        setup.start_program_with(without_public_ip);
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, NO_PUBLIC_IP);
        assert!(!old_file.exists());

        let lookup = || Err(io::ErrorKind::NotFound.into());
        setup
            .reset(Behavior {
                lookup,
                ..Behavior::default()
            })
            .await;
        fs::create_dir(setup.server.vpn_dir()).unwrap();
        fs::write(&old_file, "old file").unwrap();
        setup.save(FILE).await;
        assert_eq!(setup.result().await, SERVER_NOT_FOUND);
        assert!(!old_file.exists());

        setup.reset(Behavior::default()).await;
        fs::create_dir(setup.server.vpn_dir()).unwrap();
        fs::write(&old_file, "old file").unwrap();
        fs::remove_file(data_dir.join("vpn.env")).unwrap();
        setup.save(&file_with_address()).await;
        assert_eq!(setup.result().await, INTERNAL);
        assert!(!old_file.exists());
    }
}

mod logout_during_test {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let setup = Setup::new(Behavior::default()).await;
        setup.system.hold_starts();
        setup.save(&file_with_address()).await;

        let logout = Request::post("/api/logout")
            .header(
                header::COOKIE,
                format!("{SESSION_COOKIE}={}", setup.tokens.admin),
            )
            .body(Body::empty())
            .unwrap();
        send(setup.server.app.clone(), logout).await;
        let answer = setup.request_status(&setup.tokens.admin).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.body, "");

        // the test still ends without a session
        setup.system.starts.add_permits(1);
        setup.wait_for_call(WHOAMI, 3).await;
    }
}

mod program_restart {
    use super::*;

    #[tokio::test]
    async fn starts_apps_again() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;
        setup.system.hold_starts();

        setup.start_program();

        assert_eq!(setup.step_states().await, STARTING);
        setup.wait_for_call(START, 2).await;
        setup.system.starts.add_permits(1);
        assert_eq!(setup.result().await, FINISHED);
        setup.wait_for_call(START_JACKUI, 2).await;
    }
}

mod failed_test {
    use super::*;

    #[tokio::test]
    async fn keeps_reason() {
        let setup = Setup::new(Behavior {
            start: || Ok(false),
            ..Behavior::default()
        })
        .await;
        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, START_FAILED);
        assert_eq!(summarize(&setup.status().await), START_FAILED);

        setup.system.hold_starts();
        setup.save(&file_with_address()).await;
        assert_eq!(setup.step_states().await, STARTING);
    }

    #[tokio::test(start_paused = true)]
    async fn runs_until_unit_stops() {
        let setup = Setup::new(Behavior {
            delay: Duration::from_secs(1),
            without_tunnel: Some(ok(VPN_ADDRESS)),
            ..Behavior::default()
        })
        .await;
        setup.save(FILE).await;
        setup.wait_for_call(STOP, 2).await;

        let mut status = setup.status().await;
        assert_eq!(status["status"], "running");
        assert_eq!(
            step_states(&status),
            ["done", "done", "failed", "waiting", "waiting"]
        );

        setup.result().await;
        let steps = status["steps"].take();
        assert_eq!(setup.status().await["steps"], steps);
    }

    #[tokio::test(start_paused = true)]
    async fn stops_time() {
        let setup = Setup::new(Behavior {
            delay: Duration::from_secs(1),
            without_tunnel: Some(ok(VPN_ADDRESS)),
            ..Behavior::default()
        })
        .await;
        setup.save(FILE).await;
        setup.result().await;

        let status = setup.status().await;
        sleep(Duration::from_secs(60)).await;

        assert_eq!(
            step_states(&status),
            ["done", "done", "failed", "waiting", "waiting"]
        );
        assert_eq!(status["vpn_address"], VPN_ADDRESS);
        assert_eq!(setup.status().await, status);
    }
}

mod new_file_after_test {
    use super::*;

    #[tokio::test]
    async fn clears_results() {
        let setup = Setup::new(Behavior::default()).await;
        setup.save(FILE).await;
        assert_eq!(setup.result().await, FINISHED);

        setup.system.hold_starts();
        setup.save(&file_with_address()).await;
        setup.wait_for_call(START, 2).await;

        let status = setup.status().await;
        assert_eq!(status["server"], "203.0.113.9");
        assert_eq!(status["vpn_address"], Value::Null);
        assert_eq!(step_states(&status), STARTING);
        for step in 1..5 {
            assert_eq!(status["steps"][step]["milliseconds"], 0);
        }
    }
}
