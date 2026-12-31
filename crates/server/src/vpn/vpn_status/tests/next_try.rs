use tokio::time::Instant;

use crate::vpn::{Failure, VpnStatus};

mod due_run {
    use super::*;

    #[test]
    fn has_1_second_left() {
        let mut status = VpnStatus::new();
        status.fail(
            Failure::AddressNotHidden,
            String::new(),
            Some(Instant::now()),
        );

        let json = serde_json::to_value(status).unwrap();

        assert_eq!(json["next_try_seconds"], 1);
    }
}
