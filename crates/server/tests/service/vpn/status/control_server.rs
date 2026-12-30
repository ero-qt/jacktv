use std::fs;

use super::{
    INTERNAL, NO_CONNECTION, PUT_STOPPED, START, STOP, Setup, WHOAMI, assert_failure,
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

        assert_failure(behaviors, NO_CONNECTION).await;
    }
}

mod refused_cut {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let mut setup = Setup::new(Behavior::default()).await;

        for vpn_change in [401, 500] {
            setup
                .reset(Behavior {
                    vpn_change,
                    ..Behavior::default()
                })
                .await;

            setup.save(&file_with_address()).await;

            assert_eq!(setup.result().await, NO_CONNECTION);
            assert_eq!(*setup.vpn.calls(), [STOP, START, WHOAMI, PUT_STOPPED, STOP]);
        }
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

        assert_eq!(setup.result().await, NO_CONNECTION);
        assert_eq!(*setup.vpn.calls(), [STOP, START, STOP]);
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
