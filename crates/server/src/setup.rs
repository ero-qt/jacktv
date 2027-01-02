mod unit_failure;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use serde::Serialize;
use tokio::{
    select,
    sync::watch,
    time::{Instant, sleep_until},
};

use crate::{
    Settings, System, private_file, report,
    system::short_name,
    vpn::{Action, Failure, VPN_FILE, VPN_UNIT, VpnStatus},
};

/// Path of the empty file in the data folder that exists after a run with the current WireGuard file
/// has finished.
pub const FINISHED_FILE: &str = "setup_finished";

/// Times between a failure and the next run. The last one repeats.
const WAITS: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
];

/// Status of the latest run as the API returns it.
#[derive(Serialize)]
pub(crate) struct SetupStatus {
    #[serde(flatten)]
    run: VpnStatus,
    /// Whether a run with the current WireGuard file has finished before.
    finished_before: bool,
}

struct State {
    /// Number of the latest run, 0 before the first run. A run that repeats by itself keeps its
    /// number.
    run: u64,
    status: Option<VpnStatus>,
    /// Whether a run with the current WireGuard file has finished before.
    finished_before: bool,
    /// Path of the file that keeps `finished_before` through a restart of `jacktv`.
    finished_file: PathBuf,
}

/// Tests the VPN in the background, starts the apps after a passed test, starts an app again after
/// it ends and stops the apps when the VPN stops working.
pub(crate) struct Setup {
    state: Arc<Mutex<State>>,
    latest_run: watch::Sender<u64>,
}

impl Setup {
    /// Starts the first run if the WireGuard file exists.
    pub(crate) fn new(settings: Settings, system: impl System) -> Self {
        // also starts if the folder is unreadable because the run then fails with a reason
        let file_exists = settings
            .data_dir
            .join(VPN_FILE)
            .try_exists()
            .unwrap_or(true);

        let finished_file = settings.data_dir.join(FINISHED_FILE);
        let state = Arc::new(Mutex::new(State {
            run: 0,
            status: None,
            // repeats runs if the folder is unreadable because the apps could otherwise stay off
            // after a short disk error
            finished_before: finished_file.try_exists().unwrap_or(true),
            finished_file,
        }));
        let (latest_run, runs) = watch::channel(0);
        let worker = Worker {
            settings,
            system,
            state: Arc::clone(&state),
        };
        tokio::spawn(worker.work(runs));

        let setup = Self { state, latest_run };
        if file_exists {
            setup.start();
        }
        setup
    }

    /// Starts a new run, which replaces the current run.
    pub(crate) fn start(&self) {
        self.start_locked(&mut lock(&self.state));
    }

    /// Replaces the WireGuard file and starts a new run.
    pub(crate) fn replace_file(&self, save: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        // stays locked because an older run could otherwise finish with the old file and create
        // `finished_file` again
        let mut state = lock(&self.state);
        match fs::remove_file(&state.finished_file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }

        if let Err(error) = save() {
            if state.finished_before {
                create_finished_file(&state.finished_file);
            }
            return Err(error);
        }

        state.finished_before = false;
        self.start_locked(&mut state);
        Ok(())
    }

    fn start_locked(&self, state: &mut State) {
        state.run += 1;
        state.status = Some(VpnStatus::new());

        // sends while `state` is locked because 2 calls at once could otherwise send the older
        // number last
        self.latest_run.send_replace(state.run);
    }

    /// Starts a new run if there was a run before and returns whether it did.
    pub(crate) fn start_again(&self) -> bool {
        let ran_before = lock(&self.state).status.is_some();
        if ran_before {
            self.start();
        }
        ran_before
    }

    /// Returns `None` unless the latest run has failed.
    pub(crate) fn report(&self) -> Option<String> {
        lock(&self.state).status.as_ref()?.report.clone()
    }

    /// Returns `None` before the first run.
    pub(crate) fn status(&self) -> Option<SetupStatus> {
        let state = lock(&self.state);
        let mut run = state.status.clone()?;
        run.measure_step();

        Some(SetupStatus {
            run,
            finished_before: state.finished_before,
        })
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates the file that lets runs repeat after a restart of `jacktv`. A failure only goes to the log
/// because the apps run without the file.
fn create_finished_file(path: &Path) {
    if let Err(error) = private_file::save_bytes(path, b"") {
        eprintln!("can't write '{}': {error}", path.display());
    }
}

/// Returns the time until the next run from the number of earlier failures. A finished run doesn't
/// set this number to 0 because an app that always crashes would otherwise repeat runs every 30
/// seconds.
fn wait_before_run(failed_runs: usize) -> Duration {
    WAITS[failed_runs.min(WAITS.len() - 1)]
}

pub(crate) struct Worker<S> {
    pub(crate) settings: Settings,
    pub(crate) system: S,
    state: Arc<Mutex<State>>,
}

impl<S: System> Worker<S> {
    async fn work(self, mut runs: watch::Receiver<u64>) {
        while runs.changed().await.is_ok() {
            loop {
                let run = *runs.borrow_and_update();

                select! {
                    biased;
                    // drops the current run
                    change = runs.changed() => {
                        if change.is_err() {
                            return;
                        }
                    }
                    () = self.keep_running(run) => break,
                }
            }
        }
    }

    /// Sets up the apps and stops them when the VPN or an app stops working. Repeats this after a
    /// failure if a run with the current WireGuard file has finished before.
    async fn keep_running(&self, run: u64) {
        let mut failed_runs = 0;

        loop {
            let failure = if let Err(failure) = self.set_up(run).await {
                failure
            } else {
                self.remember_finish(run);
                self.watch(run, &mut failed_runs).await
            };
            self.stop_after(run, &failure).await;

            let status = lock(&self.state).status.clone();
            let Some(status) = status else { return };
            let report = report::write(&status, &failure, &self.settings, &self.system).await;
            let next_try = lock(&self.state)
                .finished_before
                .then(|| Instant::now() + wait_before_run(failed_runs));
            self.update(run, |status| status.fail(failure, report, next_try));

            let Some(next_try) = next_try else { return };
            sleep_until(next_try).await;
            failed_runs += 1;
            self.update(run, |status| *status = VpnStatus::new());
        }
    }

    /// Tests the VPN and starts the apps.
    async fn set_up(&self, run: u64) -> Result<(), Failure> {
        self.test_vpn(run).await?;
        self.start_apps(run).await
    }

    /// Checks the VPN and the apps of a finished run until the VPN or an app stops working.
    async fn watch(&self, run: u64, failed_runs: &mut usize) -> Failure {
        let (sender, receiver) = watch::channel(false);

        // runs both at once because a restart of an app can take longer than the time between 2
        // checks of the VPN
        select! {
            biased;
            failure = self.watch_vpn(run, sender) => {
                *failed_runs = 0;
                failure
            }
            Some(failure) = self.watch_apps(run, receiver, failed_runs) => failure,
        }
    }

    /// Ends the current step as failed and stops the apps. Keeps the VPN on if only an app failed.
    async fn stop_after(&self, run: u64, failure: &Failure) {
        self.update(run, VpnStatus::fail_step);

        let is_app_failure = matches!(failure, Failure::AppNotStarted { .. });
        // the apps stop with the VPN's unit unless its stop fails
        if is_app_failure || self.stop_unit(VPN_UNIT).await.is_err() {
            self.stop_apps().await;
        }
    }

    fn remember_finish(&self, run: u64) {
        let mut state = lock(&self.state);

        if state.run == run {
            state.finished_before = true;
            create_finished_file(&state.finished_file);
        }
    }

    pub(crate) fn set_action(&self, run: u64, action: Action) {
        self.update(run, |status| status.set_action(action));
    }

    /// Remembers when a unit last started because the report leaves out older logs.
    pub(crate) fn note_start(&self, run: u64, unit: &'static str) {
        self.update(run, |status| {
            let unit = short_name(unit);
            status.unit_starts.retain(|(name, _)| *name != unit);
            status.unit_starts.push((unit, SystemTime::now()));
        });
    }

    /// Changes the status unless a newer run has started.
    pub(crate) fn update(&self, run: u64, change: impl FnOnce(&mut VpnStatus)) {
        let mut state = lock(&self.state);

        if state.run == run
            && let Some(status) = &mut state.status
        {
            change(status);
        }
    }
}

#[cfg(test)]
mod tests {
    mod wait;
}
