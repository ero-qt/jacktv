use std::collections::HashMap;

use crate::cause::Cause;

// values of `ExecMainCode` from `siginfo_t`
const EXITED: i32 = 1;
const KILLED: i32 = 2;
const DUMPED: i32 = 3;

/// Returns the name of a unit without the suffix `.service`.
pub(crate) fn short_name(unit: &str) -> &str {
    unit.trim_end_matches(".service")
}

/// The properties of a unit that show why it failed.
pub(crate) struct UnitState<'a> {
    unit: &'a str,
    properties: HashMap<&'a str, &'a str>,
}

impl<'a> UnitState<'a> {
    /// Reads the output of `systemctl show`.
    pub(crate) fn new(unit: &'a str, output: &'a str) -> Self {
        Self {
            unit: short_name(unit),
            properties: output
                .lines()
                .filter_map(|line| line.split_once('='))
                .collect(),
        }
    }

    /// Returns why the last start or run failed.
    pub(crate) fn failure(&self) -> Option<Cause> {
        let unit = self.unit.to_owned();
        let result = self.property("Result");
        let number = |name| self.property(name).parse().unwrap_or(0);
        let status = number("ExecMainStatus");

        Some(match (result, number("ExecMainCode")) {
            ("" | "success", _) => return None,
            ("exit-code", EXITED) if status != 0 => Cause::ExitCode { unit, code: status },
            ("signal" | "core-dump", KILLED | DUMPED) => Cause::Signal {
                unit,
                signal: status,
            },
            ("start-limit-hit", _) => Cause::StartLimit { unit },
            ("timeout", _) => Cause::StartTimeout {
                unit,
                seconds: read_seconds(self.property("TimeoutStartUSec")),
            },
            _ => Cause::UnitResult {
                unit,
                result: result.to_owned(),
            },
        })
    }

    /// Returns why the unit is off, `None` for a unit that is on or starts.
    pub(crate) fn end(&self) -> Option<Cause> {
        if matches!(
            self.property("ActiveState"),
            "active" | "activating" | "reloading"
        ) {
            return None;
        }

        Some(self.failure().unwrap_or_else(|| Cause::NotRunning {
            unit: self.unit.to_owned(),
        }))
    }

    fn property(&self, name: &str) -> &str {
        self.properties.get(name).copied().unwrap_or_default()
    }
}

/// Reads a time like `1min 30s`. Returns `None` for `infinity`, units under a second and an empty
/// text.
fn read_seconds(time: &str) -> Option<u64> {
    if time.is_empty() {
        return None;
    }

    time.split_whitespace()
        .map(|part| {
            let digits = part.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            let factor = match &part[digits.len()..] {
                "s" => 1,
                "min" => 60,
                "h" => 60 * 60,
                _ => return None,
            };
            digits.parse::<u64>().ok()?.checked_mul(factor)
        })
        .sum()
}
