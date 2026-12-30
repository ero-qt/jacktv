use std::{
    net::{Ipv4Addr, SocketAddr},
    time::SystemTime,
};

use serde::Serialize;
use serde_json::json;
use tokio::time::Instant;

use super::{
    VPN_UNIT,
    gluetun::{STATUS_PATH, TunnelStatus, WHOAMI_PATH},
};
use crate::{
    apps::{HEALTH_PATH, JACKETT_UNIT, JACKUI_UNIT, POSTGRES_UNIT},
    cause::Cause,
    system::{IGNORE_REQUIREMENTS, short_name},
};

/// Progress and results of 1 run, which tests the VPN and starts the apps.
#[derive(Clone, Serialize)]
pub(crate) struct VpnStatus {
    #[serde(flatten)]
    state: RunState,
    /// Name or address of the VPN server.
    pub(super) server: Option<String>,
    pub(crate) public_ip: Option<Ipv4Addr>,
    /// Address that websites see through the VPN.
    pub(crate) vpn_address: Option<Ipv4Addr>,
    pub(crate) steps: [Step; 5],
    /// Start times of the units in this run. The names don't have the suffix `.service`.
    #[serde(skip)]
    pub(crate) unit_starts: Vec<(&'static str, SystemTime)>,
    #[serde(skip)]
    pub(crate) report: Option<String>,
    #[serde(skip)]
    current: usize,
    #[serde(skip)]
    current_start: Instant,
}

#[derive(Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum RunState {
    Running,
    Finished,
    Failed(Failure),
}

#[derive(Clone, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub(crate) enum Failure {
    NoConnection { cause: Cause },
    AddressNotHidden,
    KillSwitchFailed,
    ServerNotFound,
    NoPublicIp,
    AppNotStarted { cause: Cause },
    Internal { cause: Cause },
}

#[derive(Clone, Serialize)]
pub(crate) struct Step {
    pub(crate) name: StepName,
    pub(crate) state: StepState,
    pub(crate) action: Option<Action>,
    pub(crate) milliseconds: u128,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepName {
    StartGluetun,
    CheckAddress,
    CheckKillSwitch,
    StartJackett,
    StartJackui,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepState {
    Waiting,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    LookUpServer,
    StopUnit,
    StartUnit,
    RequestThroughVpn,
    StopTunnel,
    RequestWithoutTunnel,
    StartTunnel,
    StartJackett,
    StartPostgres,
    StartJackui,
    RequestHealth,
}

impl Failure {
    pub(crate) fn cause(&self) -> Option<&Cause> {
        match self {
            Self::NoConnection { cause }
            | Self::AppNotStarted { cause }
            | Self::Internal { cause } => Some(cause),
            Self::AddressNotHidden
            | Self::KillSwitchFailed
            | Self::ServerNotFound
            | Self::NoPublicIp => None,
        }
    }
}

impl Action {
    /// Returns the command or request with placeholders for private values.
    pub(crate) fn command(self, jackui: SocketAddr) -> String {
        let systemctl = |verb| {
            let unit = self.unit().unwrap_or_default();
            format!("systemctl {verb} {unit}")
        };
        let set_tunnel =
            |status: TunnelStatus| format!("PUT {STATUS_PATH} {}", json!({ "status": status }));
        let request_whoami = |route| format!("GET http://<server address>{WHOAMI_PATH} {route}");

        match self {
            Self::LookUpServer => "look up <VPN server>".to_owned(),
            Self::StopUnit => systemctl("stop"),
            Self::StartUnit => systemctl("start"),
            Self::RequestThroughVpn => request_whoami("through the VPN"),
            Self::StopTunnel => set_tunnel(TunnelStatus::Stopped),
            Self::RequestWithoutTunnel => request_whoami("without the tunnel"),
            Self::StartTunnel => set_tunnel(TunnelStatus::Running),
            Self::StartJackett | Self::StartPostgres | Self::StartJackui => {
                systemctl(&format!("start {IGNORE_REQUIREMENTS}"))
            }
            Self::RequestHealth => format!("GET http://{jackui}{HEALTH_PATH}"),
        }
    }

    /// Returns the unit that the action is about, without the suffix `.service`.
    pub(crate) fn unit(self) -> Option<&'static str> {
        let unit = match self {
            Self::LookUpServer => return None,
            Self::StartJackett => JACKETT_UNIT,
            Self::StartPostgres => POSTGRES_UNIT,
            Self::StartJackui | Self::RequestHealth => JACKUI_UNIT,
            _ => VPN_UNIT,
        };

        Some(short_name(unit))
    }
}

impl VpnStatus {
    /// Starts the first step.
    pub(crate) fn new() -> Self {
        let mut steps = [
            StepName::StartGluetun,
            StepName::CheckAddress,
            StepName::CheckKillSwitch,
            StepName::StartJackett,
            StepName::StartJackui,
        ]
        .map(|name| Step {
            name,
            state: StepState::Waiting,
            action: None,
            milliseconds: 0,
        });
        steps[0].state = StepState::Running;

        Self {
            state: RunState::Running,
            server: None,
            public_ip: None,
            vpn_address: None,
            steps,
            unit_starts: Vec::new(),
            report: None,
            current: 0,
            current_start: Instant::now(),
        }
    }

    pub(crate) fn set_action(&mut self, action: Action) {
        self.steps[self.current].action = Some(action);
    }

    /// Ends the current step and starts the next step. The run is finished after the last step.
    pub(crate) fn finish_step(&mut self) {
        self.measure_step();
        let step = &mut self.steps[self.current];
        step.state = StepState::Done;
        step.action = None;

        if let Some(next) = self.steps.get_mut(self.current + 1) {
            next.state = StepState::Running;
            self.current += 1;
            self.current_start = Instant::now();
        } else {
            self.state = RunState::Finished;
        }
    }

    /// Stops the time of the current step. The status stays `running` until `fail`.
    pub(crate) fn fail_step(&mut self) {
        self.measure_step();
        self.steps[self.current].state = StepState::Failed;
    }

    pub(crate) fn fail(&mut self, failure: Failure, report: String) {
        self.state = RunState::Failed(failure);
        self.report = Some(report);
    }

    pub(crate) fn failed_step(&self) -> Option<&Step> {
        self.steps
            .iter()
            .find(|step| matches!(step.state, StepState::Failed))
    }

    /// Updates the time of the current step if it still runs.
    pub(crate) fn measure_step(&mut self) {
        let step = &mut self.steps[self.current];
        if matches!(step.state, StepState::Running) {
            step.milliseconds = self.current_start.elapsed().as_millis();
        }
    }
}
