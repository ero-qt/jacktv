use serde_json::{Value, json};

use crate::{cause::Cause, system::UnitState};

fn failure(properties: &str) -> Option<Cause> {
    UnitState::new("jacktv-vpn.service", properties).failure()
}

fn timeout_seconds(time: &str) -> Option<u64> {
    match failure(&format!("Result=timeout\nTimeoutStartUSec={time}")) {
        Some(Cause::StartTimeout { seconds, .. }) => seconds,
        cause => panic!("{cause:?}"),
    }
}

fn assert_failure(properties: &str, cause: &Value) {
    assert_eq!(json!(failure(properties)), *cause, "{properties}");
}

mod signal {
    use super::*;

    #[test]
    fn has_number() {
        for properties in [
            "Result=signal\nExecMainCode=2\nExecMainStatus=9",
            "Result=core-dump\nExecMainCode=3\nExecMainStatus=9",
        ] {
            assert_failure(
                properties,
                &json!({ "type": "signal", "unit": "jacktv-vpn", "signal": 9 }),
            );
        }
    }
}

mod start_limit {
    use super::*;

    #[test]
    fn hides_exit_code() {
        assert_failure(
            "Result=start-limit-hit\nExecMainCode=1\nExecMainStatus=125",
            &json!({ "type": "start_limit", "unit": "jacktv-vpn" }),
        );
    }
}

mod start_timeout {
    use super::*;

    #[test]
    fn has_unit_and_seconds() {
        assert_failure(
            "Result=timeout\nTimeoutStartUSec=1min 30s",
            &json!({ "type": "start_timeout", "unit": "jacktv-vpn", "seconds": 90 }),
        );
    }

    #[test]
    fn has_seconds() {
        for (time, seconds) in [
            ("20s", Some(20)),
            ("1min 30s", Some(90)),
            ("1h 1min 1s", Some(3661)),
            ("infinity", None),
            ("500ms", None),
            ("", None),
        ] {
            assert_eq!(timeout_seconds(time), seconds, "{time}");
        }
    }
}

mod other_result {
    use super::*;

    #[test]
    fn is_kept() {
        assert_failure(
            "Result=protocol\nExecMainCode=1\nExecMainStatus=0",
            &json!({ "type": "unit_result", "unit": "jacktv-vpn", "result": "protocol" }),
        );
    }
}

mod failed_control_process {
    use super::*;

    // the main process has the exit status 0 if `ExecStartPre` fails
    #[test]
    fn has_result() {
        assert_eq!(
            failure("Result=exit-code\nExecMainCode=0\nExecMainStatus=0"),
            Some(Cause::UnitResult {
                unit: "jacktv-vpn".to_owned(),
                result: "exit-code".to_owned(),
            })
        );
    }
}

mod missing_unit {
    use super::*;

    #[test]
    fn is_not_running() {
        assert_eq!(
            UnitState::new("jacktv-vpn.service", "").end(),
            Some(Cause::NotRunning {
                unit: "jacktv-vpn".to_owned(),
            })
        );
    }
}
