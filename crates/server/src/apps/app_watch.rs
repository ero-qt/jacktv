use std::time::Duration;

use tokio::{sync::watch, time::Instant};

use super::{JACKETT, JACKUI, POSTGRES};
use crate::{System, setup::Worker, system::UnitState, vpn::Failure};

/// The apps stop if one of them ends again after this many restarts within `RESTART_WINDOW`.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(10 * 60);

impl<S: System> Worker<S> {
    /// Looks at the apps of a finished run after each passed check of the VPN and starts an app
    /// again if its unit is off. Returns the failure after too many restarts or a failed restart,
    /// or `None` if the checks end.
    ///
    /// Sets `failed_runs` to 0 after the apps have run for `RESTART_WINDOW` without a restart.
    pub(crate) async fn watch_apps(
        &self,
        run: u64,
        mut vpn_works: watch::Receiver<bool>,
        failed_runs: &mut usize,
    ) -> Option<Failure> {
        let mut running_since = Instant::now();
        let mut restarts: Vec<Instant> = Vec::new();

        loop {
            // waits for a new check because a restart can take longer than the time between 2 checks
            vpn_works.mark_unchanged();
            vpn_works.changed().await.ok()?;

            for app in [&JACKETT, &POSTGRES, &JACKUI] {
                // waits before each app because the next check can start during a restart
                vpn_works.wait_for(|works| *works).await.ok()?;
                let Ok(output) = self.system.show_unit(app.unit).await else {
                    break;
                };
                let Some(cause) = UnitState::new(app.unit, &output).end() else {
                    continue;
                };

                let start = Instant::now();
                restarts.retain(|restart| restart.elapsed() < RESTART_WINDOW);
                let result = if restarts.len() == MAX_RESTARTS {
                    Err((app.start, cause))
                } else {
                    restarts.push(start);
                    self.start_app(run, app).await
                };

                if let Err((action, cause)) = result {
                    self.update(run, |status| status.return_to(app.step, action, start));
                    return Some(Failure::AppNotStarted { cause });
                }
                running_since = Instant::now();
            }

            if running_since.elapsed() >= RESTART_WINDOW {
                *failed_runs = 0;
            }
        }
    }
}
