use std::fs;

use super::{
    INTERNAL, PUT_STOPPED, START, START_FAILED, STOP, Setup, WHOAMI, assert_failure,
    file_with_address,
};
use crate::vpn::fakes::Behavior;

mod vpn_not_running {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let behaviors = [
            (200, r#"{"status":"stopped"}"#),
            (200, r#"{"status":"Running"}"#),
            (200, r#"{"status":"runn"#),
            (200, ""),
            (401, r#"{"status":"running"}"#),
        ]
        .map(|vpn_status| Behavior {
            vpn_status,
            ..Behavior::default()
        });

        assert_failure(behaviors, START_FAILED).await;
    }
}

mod refused_stop {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;

        for tunnel_stop in [401, 500] {
            setup
                .reset(Behavior {
                    tunnel_stop,
                    ..Behavior::default()
                })
                .await;

            setup.save(&file_with_address()).await;

            assert_eq!(
                setup.result().await,
                "check_kill_switch stop_tunnel: no_connection"
            );
            assert_eq!(
                *setup.system.calls(),
                [STOP, START, WHOAMI, PUT_STOPPED, STOP]
            );
        }
    }
}

mod refused_start {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let behaviors = [401, 500].map(|tunnel_start| Behavior {
            tunnel_start,
            ..Behavior::default()
        });

        assert_failure(behaviors, "check_kill_switch start_tunnel: no_connection").await;
    }
}

mod wrong_key {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let setup = Setup::new(Behavior::default()).await;
        let vpn_env = "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={\"apikey\":\"other\"}";
        fs::write(setup.server.data_dir.path().join("vpn.env"), vpn_env).unwrap();

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, START_FAILED);
        assert_eq!(*setup.system.calls(), [STOP, START, STOP]);
    }
}

mod missing_vpn_env {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let setup = Setup::new(Behavior::default()).await;
        fs::remove_file(setup.server.data_dir.path().join("vpn.env")).unwrap();

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, INTERNAL);
        setup.assert_stopped();
    }
}
