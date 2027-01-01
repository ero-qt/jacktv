mod app_watch;

use std::{io, net::SocketAddr, time::Duration};

use axum::http::{Request, StatusCode, header};
use tokio::time::Instant;

use crate::{
    System,
    cause::Cause,
    http::{self, RequestError, repeat_until_answer},
    setup::Worker,
    vpn::{Action, Failure, StepName, VPN_UNIT, VpnStatus},
};

pub(crate) const JACKETT_UNIT: &str = "jacktv-jackett.service";
pub(crate) const POSTGRES_UNIT: &str = "jacktv-postgres.service";
pub(crate) const JACKUI_UNIT: &str = "jacktv-jackui.service";

pub(crate) const HEALTH_PATH: &str = "/healthz";

/// Time that JackUI has to get healthy after its unit has started, 15 seconds more than the health
/// check in JackUI's Dockerfile allows. Includes the first setup of the database.
const JACKUI_START_LIMIT: Duration = Duration::from_secs(120);

/// The unit of an app and its place in a run.
struct App {
    unit: &'static str,
    step: StepName,
    start: Action,
    dependencies: &'static [&'static str],
}

const JACKETT: App = App {
    unit: JACKETT_UNIT,
    step: StepName::StartJackett,
    start: Action::StartJackett,
    dependencies: &[VPN_UNIT],
};
const POSTGRES: App = App {
    unit: POSTGRES_UNIT,
    step: StepName::StartJackui,
    start: Action::StartPostgres,
    dependencies: &[VPN_UNIT],
};
const JACKUI: App = App {
    unit: JACKUI_UNIT,
    step: StepName::StartJackui,
    start: Action::StartJackui,
    dependencies: &[VPN_UNIT, POSTGRES_UNIT],
};

impl<S: System> Worker<S> {
    pub(crate) async fn start_apps(&self, run: u64) -> Result<(), Failure> {
        let app_not_started = |(_, cause)| Failure::AppNotStarted { cause };

        self.start_app(run, &JACKETT)
            .await
            .map_err(app_not_started)?;
        self.update(run, VpnStatus::finish_step);

        for app in [&POSTGRES, &JACKUI] {
            self.start_app(run, app).await.map_err(app_not_started)?;
        }
        self.update(run, VpnStatus::finish_step);

        Ok(())
    }

    /// Stops all apps, even if this run didn't start them.
    pub(crate) async fn stop_apps(&self) {
        for unit in [JACKUI_UNIT, POSTGRES_UNIT, JACKETT_UNIT] {
            // goes on after a failure because the run has already failed
            let _: Result<(), Cause> = self.stop_unit(unit).await;
        }
    }

    /// Starts an app. For JackUI, also waits until it answers. Returns the failed action with its
    /// cause.
    async fn start_app(&self, run: u64, app: &App) -> Result<(), (Action, Cause)> {
        self.set_action(run, app.start);
        self.note_start(run, app.unit);

        let start = self.system.start_app(app.unit).await;
        self.check_start(start, app.unit, app.dependencies)
            .await
            .map_err(|cause| (app.start, cause))?;

        if app.unit == JACKUI_UNIT {
            self.set_action(run, Action::RequestHealth);
            self.wait_for_jackui()
                .await
                .map_err(|cause| (Action::RequestHealth, cause))?;
        }
        Ok(())
    }

    async fn wait_for_jackui(&self) -> Result<(), Cause> {
        let health = repeat_until_answer(Instant::now(), JACKUI_START_LIMIT, || {
            request_health(self.settings.jackui)
        })
        .await;

        match health {
            Ok(()) => Ok(()),
            Err(cause) => {
                let units = [VPN_UNIT, POSTGRES_UNIT, JACKUI_UNIT];
                Err(self.check_units(cause, &units).await)
            }
        }
    }
}

async fn request_health(address: SocketAddr) -> Result<(), RequestError> {
    let request = Request::get(HEALTH_PATH)
        .header(header::HOST, address.to_string())
        .body(String::new())
        .map_err(io::Error::other)?;

    match http::send(address, request).await?.status() {
        StatusCode::OK => Ok(()),
        status => Err(RequestError::Status(status.as_u16())),
    }
}
