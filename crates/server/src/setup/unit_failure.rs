use std::{io, process::Output};

use super::Worker;
use crate::{System, cause::Cause, system::UnitState};

impl<S: System> Worker<S> {
    pub(crate) async fn stop_unit(&self, unit: &'static str) -> Result<(), Cause> {
        check_command(self.system.systemctl("stop", unit).await).map_err(|(cause, _)| cause)
    }

    /// Finds the reason of a failed start in the unit or in the units it depends on.
    pub(crate) async fn check_start(
        &self,
        result: io::Result<Output>,
        unit: &'static str,
        dependencies: &[&'static str],
    ) -> Result<(), Cause> {
        let Err((cause, stderr)) = check_command(result) else {
            return Ok(());
        };
        if cause == Cause::NotAllowed {
            return Err(cause);
        }

        // skips the unit itself because it still has the result of an earlier start if systemd
        // didn't start it
        if !stderr.contains("dependency job")
            && let Ok(output) = self.system.show_unit(unit).await
            && let Some(cause) = UnitState::new(unit, &output).failure()
        {
            return Err(cause);
        }

        Err(self.find_ended_unit(dependencies).await.unwrap_or(cause))
    }

    /// Replaces the cause of a failed request if a unit behind the request is off.
    pub(crate) async fn check_units(&self, cause: Cause, units: &[&'static str]) -> Cause {
        self.find_ended_unit(units).await.unwrap_or(cause)
    }

    async fn find_ended_unit(&self, units: &[&'static str]) -> Option<Cause> {
        for unit in units {
            if let Ok(output) = self.system.show_unit(unit).await
                && let Some(cause) = UnitState::new(unit, &output).end()
            {
                return Some(cause);
            }
        }

        None
    }
}

/// Returns the cause and the lowercase error output of a failed `systemctl`.
fn check_command(result: io::Result<Output>) -> Result<(), (Cause, String)> {
    let output = match result {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => output,
        Err(error) => {
            eprintln!("can't run systemctl: {error}");
            let error = error.to_string();
            return Err((Cause::Systemctl { error }, String::new()));
        }
    };

    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    let cause = if stderr.contains("authentication required") || stderr.contains("access denied") {
        Cause::NotAllowed
    } else {
        Cause::Systemctl {
            error: output.status.to_string(),
        }
    };

    Err((cause, stderr))
}
