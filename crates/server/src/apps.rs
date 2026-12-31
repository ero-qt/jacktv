use std::{io, net::SocketAddr, time::Duration};

use axum::http::{Request, StatusCode, header};
use tokio::time::Instant;

use crate::{
    System,
    cause::Cause,
    http::{self, RequestError, repeat_until_answer},
    setup::Worker,
    vpn::{Action, Failure, VPN_UNIT, VpnStatus},
};

pub(crate) const JACKETT_UNIT: &str = "jacktv-jackett.service";
pub(crate) const POSTGRES_UNIT: &str = "jacktv-postgres.service";
pub(crate) const JACKUI_UNIT: &str = "jacktv-jackui.service";

pub(crate) const HEALTH_PATH: &str = "/healthz";

/// Time that JackUI has to get healthy after its unit has started, 15 seconds more than the health
/// check in JackUI's Dockerfile allows. Includes the first setup of the database.
const JACKUI_START_LIMIT: Duration = Duration::from_secs(120);

impl<S: System> Worker<S> {
    pub(crate) async fn start_apps(&self, run: u64) -> Result<(), Failure> {
        self.start_app(run, Action::StartJackett, JACKETT_UNIT, &[VPN_UNIT])
            .await?;
        self.update(run, VpnStatus::finish_step);

        self.start_app(run, Action::StartPostgres, POSTGRES_UNIT, &[VPN_UNIT])
            .await?;
        self.start_app(
            run,
            Action::StartJackui,
            JACKUI_UNIT,
            &[VPN_UNIT, POSTGRES_UNIT],
        )
        .await?;
        self.set_action(run, Action::RequestHealth);
        let health = repeat_until_answer(Instant::now(), JACKUI_START_LIMIT, || {
            request_health(self.settings.jackui)
        })
        .await;
        if let Err(cause) = health {
            let units = [VPN_UNIT, POSTGRES_UNIT, JACKUI_UNIT];
            let cause = self.check_units(cause, &units).await;
            return Err(Failure::AppNotStarted { cause });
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

    async fn start_app(
        &self,
        run: u64,
        action: Action,
        unit: &'static str,
        dependencies: &[&'static str],
    ) -> Result<(), Failure> {
        self.set_action(run, action);
        self.note_start(run, unit);

        let start = self.system.start_app(unit).await;
        self.check_start(start, unit, dependencies)
            .await
            .map_err(|cause| Failure::AppNotStarted { cause })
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
