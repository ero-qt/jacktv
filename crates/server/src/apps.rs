use std::{io, net::SocketAddr, time::Duration};

use axum::http::{Request, StatusCode, header};
use tokio::time::{sleep, timeout};

use crate::{
    System,
    http::{self, ANSWER_TIMEOUT},
    setup::{Worker, has_succeeded},
    vpn::{Action, Failure, VpnStatus},
};

const JACKETT_UNIT: &str = "jacktv-jackett.service";
const POSTGRES_UNIT: &str = "jacktv-postgres.service";
const JACKUI_UNIT: &str = "jacktv-jackui.service";

/// Time that JackUI has to get healthy after its unit has started, 15 seconds more than the health
/// check in JackUI's Dockerfile allows. Includes the first setup of the database.
const JACKUI_START_LIMIT: Duration = Duration::from_secs(120);
const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(1);

impl<S: System> Worker<S> {
    pub(crate) async fn start_apps(&self, run: u64) -> Result<(), Failure> {
        self.start_app(run, Action::StartJackett, JACKETT_UNIT)
            .await?;
        self.update(run, VpnStatus::finish_step);

        self.start_app(run, Action::StartPostgres, POSTGRES_UNIT)
            .await?;
        self.start_app(run, Action::StartJackui, JACKUI_UNIT)
            .await?;
        self.set_action(run, Action::RequestHealth);
        timeout(JACKUI_START_LIMIT, wait_for_jackui(self.settings.jackui))
            .await
            .map_err(|_| Failure::AppNotStarted)?;
        self.update(run, VpnStatus::finish_step);

        Ok(())
    }

    /// Stops all apps, even if this run didn't start them.
    pub(crate) async fn stop_apps(&self) {
        for unit in [JACKUI_UNIT, POSTGRES_UNIT, JACKETT_UNIT] {
            self.systemctl("stop", unit).await;
        }
    }

    async fn start_app(&self, run: u64, action: Action, unit: &'static str) -> Result<(), Failure> {
        self.set_action(run, action);

        if has_succeeded(self.system.start_app(unit).await) {
            Ok(())
        } else {
            Err(Failure::AppNotStarted)
        }
    }
}

async fn wait_for_jackui(address: SocketAddr) {
    while !matches!(
        timeout(ANSWER_TIMEOUT, request_health(address)).await,
        Ok(Ok(StatusCode::OK))
    ) {
        sleep(HEALTH_CHECK_INTERVAL).await;
    }
}

async fn request_health(address: SocketAddr) -> io::Result<StatusCode> {
    let request = Request::get("/healthz")
        .header(header::HOST, address.to_string())
        .body(String::new())
        .map_err(io::Error::other)?;

    Ok(http::send(address, request).await?.status())
}
