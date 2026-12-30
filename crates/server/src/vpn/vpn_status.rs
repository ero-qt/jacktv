use std::net::Ipv4Addr;

use serde::Serialize;
use tokio::time::Instant;

/// Progress and results of 1 run, which tests the VPN and starts the apps.
#[derive(Clone, Serialize)]
pub(crate) struct VpnStatus {
    #[serde(flatten)]
    state: RunState,
    /// Name or address of the VPN server.
    pub(super) server: Option<String>,
    pub(super) public_ip: Option<Ipv4Addr>,
    /// Address that websites see through the VPN.
    pub(super) vpn_address: Option<Ipv4Addr>,
    steps: [Step; 5],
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
    NoConnection,
    AddressNotHidden,
    KillSwitchFailed,
    ServerNotFound,
    NoPublicIp,
    AppNotStarted,
    Internal,
}

#[derive(Clone, Serialize)]
struct Step {
    name: StepName,
    state: StepState,
    action: Option<Action>,
    milliseconds: u128,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepName {
    StartGluetun,
    CheckAddress,
    CheckKillSwitch,
    StartJackett,
    StartJackui,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepState {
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

    pub(crate) fn fail(&mut self, failure: Failure) {
        self.state = RunState::Failed(failure);
    }

    /// Updates the time of the current step if it still runs.
    pub(crate) fn measure_step(&mut self) {
        let step = &mut self.steps[self.current];
        if matches!(step.state, StepState::Running) {
            step.milliseconds = self.current_start.elapsed().as_millis();
        }
    }
}
