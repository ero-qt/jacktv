use crate::{System, system::LocalSystem};

mod failed_systemctl {
    use super::*;

    #[tokio::test]
    async fn is_error() {
        // fails because `systemctl` doesn't have this option
        let result = LocalSystem.show_unit("--invalid").await;

        assert!(result.is_err(), "{result:?}");
    }
}
