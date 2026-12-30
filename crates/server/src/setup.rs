use std::{
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::{select, sync::watch};

use crate::{
    Settings, System,
    vpn::{Action, VPN_FILE, VPN_UNIT, VpnStatus},
};

#[derive(Default)]
struct State {
    /// Number of the latest run, 0 before the first run.
    run: u64,
    status: Option<VpnStatus>,
}

/// Tests the VPN in the background and starts the apps after a passed test.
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

        let state = Arc::default();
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
        let mut state = lock(&self.state);
        state.run += 1;
        state.status = Some(VpnStatus::new());

        // sends while `state` is locked because 2 calls at once could otherwise send the older
        // number last
        self.latest_run.send_replace(state.run);
    }

    /// Starts a new run if there was a run before and returns whether it did.
    pub(crate) fn start_again(&self) -> bool {
        let ran_before = self.status().is_some();
        if ran_before {
            self.start();
        }
        ran_before
    }

    /// Returns `None` before the first run.
    pub(crate) fn status(&self) -> Option<VpnStatus> {
        let mut status = lock(&self.state).status.clone()?;
        status.measure_step();
        Some(status)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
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
                    Ok(()) = runs.changed() => {}
                    () = self.finish(run) => break,
                }
            }
        }
    }

    async fn finish(&self, run: u64) {
        let failure = if let Err(failure) = self.test_vpn(run).await {
            self.update(run, VpnStatus::fail_step);
            // the apps of an earlier run stop with the VPN's unit unless its stop fails
            if !self.systemctl("stop", VPN_UNIT).await {
                self.stop_apps().await;
            }
            failure
        } else if let Err(failure) = self.start_apps(run).await {
            self.update(run, VpnStatus::fail_step);
            self.stop_apps().await;
            failure
        } else {
            return;
        };

        self.update(run, |status| status.fail(failure));
    }

    pub(crate) async fn systemctl(&self, verb: &'static str, unit: &'static str) -> bool {
        has_succeeded(self.system.systemctl(verb, unit).await)
    }

    pub(crate) fn set_action(&self, run: u64, action: Action) {
        self.update(run, |status| status.set_action(action));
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

/// Logs the error if `systemctl` didn't run.
pub(crate) fn has_succeeded(result: io::Result<bool>) -> bool {
    result.unwrap_or_else(|error| {
        eprintln!("can't run systemctl: {error}");
        false
    })
}
