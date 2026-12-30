mod control_server;
mod server_name;
mod whoami;

use std::{fs, io, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use server::{GLUETUN_FILE, Settings};
use tokio::time::{sleep, timeout};

use super::{
    FILE, Tokens,
    fakes::{Behavior, CONTROL_KEY, FakeVpn, PUBLIC_IP, VPN_ADDRESS, ok},
};
use crate::{Answer, SESSION_COOKIE, Server, send};

const START: &str = "start jacktv-vpn.service";
const STOP: &str = "stop jacktv-vpn.service";
const WHOAMI: &str = "GET http://192.0.2.1/whoami HTTP/1.1";
const PUT_STOPPED: &str = r#"PUT {"status":"stopped"}"#;
const PUT_RUNNING: &str = r#"PUT {"status":"running"}"#;

const CONNECTING: &str = r#"{"status":"connecting"}"#;
const TESTING: &str = r#"{"status":"testing"}"#;
const CONNECTED: &str = r#"{"status":"connected"}"#;
const NO_CONNECTION: &str = r#"{"status":"failed","reason":"no_connection"}"#;
const ADDRESS_NOT_HIDDEN: &str = r#"{"status":"failed","reason":"address_not_hidden"}"#;
const TRAFFIC_WITHOUT_VPN: &str = r#"{"status":"failed","reason":"traffic_without_vpn"}"#;
const NO_PUBLIC_IP: &str = r#"{"status":"failed","reason":"no_public_ip"}"#;
const INTERNAL: &str = r#"{"status":"failed","reason":"internal"}"#;

struct Setup {
    server: Server,
    tokens: Tokens,
    vpn: FakeVpn,
}

impl Setup {
    async fn new(behavior: Behavior) -> Self {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let vpn = FakeVpn::start(behavior).await;
        let vpn_env = format!(
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={{\"auth\":\"apikey\",\"apikey\":\"{CONTROL_KEY}\"}}\n"
        );
        fs::write(server.data_dir.path().join("vpn.env"), vpn_env).unwrap();

        let mut setup = Self {
            server,
            tokens,
            vpn,
        };
        setup.start_program();
        setup
    }

    /// Starts over without a file. The accounts stay because it takes long to hash passwords.
    async fn reset(&mut self, behavior: Behavior) {
        if self.server.vpn_dir().exists() {
            fs::remove_dir_all(self.server.vpn_dir()).unwrap();
        }
        self.vpn = FakeVpn::start(behavior).await;
        self.start_program();
    }

    fn start_program(&mut self) {
        self.start_program_with(self.vpn.settings(self.server.data_dir.path()));
    }

    fn start_program_with(&mut self, settings: Settings) {
        self.server.app = server::app(settings, self.vpn.clone());
    }

    async fn save(&self, file: &str) {
        let answer = self
            .server
            .save_vpn_file(&self.tokens.admin, file.to_owned())
            .await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }

    async fn request_status(&self, token: &str) -> Answer {
        let request = Request::get("/api/vpn/status")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .body(Body::empty())
            .unwrap();

        let answer = send(self.server.app.clone(), request).await;
        for secret in [CONTROL_KEY, "private+key", &PUBLIC_IP.to_string()] {
            assert!(!answer.body.contains(secret), "{}", answer.body);
        }
        answer
    }

    async fn status(&self) -> String {
        let answer = self.request_status(&self.tokens.admin).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        answer.body
    }

    /// Waits until the test ends and returns the last status.
    async fn result(&self) -> String {
        wait_for(async || {
            let status = self.status().await;
            (status != CONNECTING && status != TESTING).then_some(status)
        })
        .await
    }

    async fn wait_for_call(&self, call: &str, count: usize) {
        wait_for(async || {
            let calls = self.vpn.calls();
            let matching_calls = calls.iter().filter(|name| *name == call);
            (matching_calls.count() == count).then_some(())
        })
        .await;
    }

    fn gluetun_file(&self) -> String {
        fs::read_to_string(self.server.data_dir.path().join(GLUETUN_FILE)).unwrap()
    }

    fn assert_stopped(&self) {
        assert_eq!(self.vpn.calls().last().unwrap(), STOP);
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

    timeout(Duration::from_secs(100), wait).await.unwrap()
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

mod complete_file {
    use super::*;

    #[tokio::test]
    async fn connects_vpn() {
        let setup = Setup::new(Behavior::default()).await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, CONNECTED);
        assert_eq!(
            *setup.vpn.calls(),
            [
                STOP,
                START,
                WHOAMI,
                PUT_STOPPED,
                WHOAMI,
                PUT_RUNNING,
                WHOAMI
            ]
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
        assert!(setup.vpn.calls().is_empty());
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

    #[tokio::test]
    async fn shows_steps() {
        let setup = Setup::new(Behavior {
            before_cut: None,
            ..Behavior::default()
        })
        .await;
        setup.vpn.hold_starts();

        setup.save(&file_with_address()).await;
        assert_eq!(setup.status().await, CONNECTING);
        setup.wait_for_call(START, 1).await;
        assert_eq!(setup.status().await, CONNECTING);

        setup.vpn.starts.add_permits(1);
        setup.wait_for_call(WHOAMI, 1).await;
        assert_eq!(setup.status().await, TESTING);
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

            assert_eq!(setup.result().await, NO_CONNECTION);
            assert_eq!(*setup.vpn.calls(), [STOP, START, STOP]);
        }
    }
}

mod unit_not_stopping {
    use super::*;

    // the VPN could still run with an older file
    #[tokio::test]
    async fn fails() {
        let setup = Setup::new(Behavior {
            stop: || Ok(false),
            ..Behavior::default()
        })
        .await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(*setup.vpn.calls(), [STOP, STOP]);
    }
}

mod missing_public_ip {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.start_program_with(Settings {
            public_ip: None,
            ..setup.vpn.settings(setup.server.data_dir.path())
        });

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, NO_PUBLIC_IP);
        assert_eq!(*setup.vpn.calls(), [STOP]);
    }
}

mod new_file_while_connecting {
    use super::*;

    #[tokio::test]
    async fn starts_over() {
        let setup = Setup::new(Behavior::default()).await;
        let new_file = file_with_address().replace("10.0.0.2", "10.0.0.3");
        setup.vpn.hold_starts();
        setup.save(&file_with_address()).await;
        setup.wait_for_call(START, 1).await;

        setup.save(&new_file).await;
        assert_eq!(setup.status().await, CONNECTING);
        setup.wait_for_call(START, 2).await;
        setup.vpn.starts.add_permits(2);

        assert_eq!(setup.result().await, CONNECTED);
        assert_eq!(setup.gluetun_file(), new_file);
        assert_eq!(
            *setup.vpn.calls(),
            [
                STOP,
                START,
                STOP,
                START,
                WHOAMI,
                PUT_STOPPED,
                WHOAMI,
                PUT_RUNNING,
                WHOAMI
            ]
        );
    }
}

mod new_file_while_testing {
    use super::*;

    #[tokio::test]
    async fn starts_over() {
        let mut setup = Setup::new(Behavior::default()).await;

        // the first test waits for the proxy's response, once before the cut and once during it
        for (before_cut, last_call) in [(None, WHOAMI), (Some(ok(VPN_ADDRESS)), PUT_STOPPED)] {
            setup
                .reset(Behavior {
                    before_cut,
                    during_cut: None,
                    ..Behavior::default()
                })
                .await;
            setup.save(&file_with_address()).await;
            setup.wait_for_call(last_call, 1).await;
            assert_eq!(setup.status().await, TESTING);

            setup.vpn.hold_starts();
            setup.save(&file_with_address()).await;
            setup.wait_for_call(START, 2).await;

            assert_eq!(setup.status().await, CONNECTING);
            assert!(
                setup
                    .vpn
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

            assert_eq!(setup.result().await, CONNECTED);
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
        assert_eq!(*setup.vpn.calls(), [STOP]);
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
            ..setup.vpn.settings(&data_dir)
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
        assert!(setup.result().await.contains("server_not_found"));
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
        setup.vpn.hold_starts();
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
        setup.vpn.starts.add_permits(1);
        setup.wait_for_call(WHOAMI, 3).await;
    }
}

mod program_restart {
    use super::*;

    #[tokio::test]
    async fn tests_again() {
        let mut setup = Setup::new(Behavior::default()).await;
        setup.save(&file_with_address()).await;
        setup.result().await;
        setup.vpn.hold_starts();

        setup.start_program();

        assert_eq!(setup.status().await, CONNECTING);
        setup.wait_for_call(START, 2).await;
        setup.vpn.starts.add_permits(1);
        assert_eq!(setup.result().await, CONNECTED);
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

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(setup.status().await, NO_CONNECTION);

        setup.vpn.hold_starts();
        setup.save(&file_with_address()).await;
        assert_eq!(setup.status().await, CONNECTING);
    }
}
