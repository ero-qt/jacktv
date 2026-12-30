use std::io;

use serde::Serialize;

use crate::vpn::TunnelStatus;

/// Describes what went wrong during an action. Units don't have their suffix `.service`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Cause {
    ExitCode {
        unit: String,
        code: i32,
    },
    Signal {
        unit: String,
        signal: i32,
    },
    StartLimit {
        unit: String,
    },
    StartTimeout {
        unit: String,
        seconds: Option<u64>,
    },
    /// Any other `Result` of a failed unit.
    UnitResult {
        unit: String,
        result: String,
    },
    NotRunning {
        unit: String,
    },
    /// Polkit denied the command.
    NotAllowed,
    /// `systemctl` didn't run or failed without a reason from the unit.
    Systemctl {
        error: String,
    },
    HttpStatus {
        status: u16,
        seconds: Option<u64>,
    },
    NoAnswer {
        seconds: u64,
    },
    ConnectionRefused {
        seconds: Option<u64>,
    },
    ConnectionFailed {
        error: String,
        seconds: Option<u64>,
    },
    InvalidAnswer {
        seconds: Option<u64>,
    },
    TunnelStatus {
        status: TunnelStatus,
    },
    File {
        operation: FileOperation,
        file: &'static str,
        error: String,
    },
    /// The file doesn't have the API key of Gluetun's control server.
    NoApiKey {
        file: &'static str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileOperation {
    Read,
    Write,
    Remove,
}

impl Cause {
    /// Returns the unit that ended or didn't start.
    pub(crate) fn unit(&self) -> Option<&str> {
        match self {
            Self::ExitCode { unit, .. }
            | Self::Signal { unit, .. }
            | Self::StartLimit { unit }
            | Self::StartTimeout { unit, .. }
            | Self::UnitResult { unit, .. }
            | Self::NotRunning { unit } => Some(unit),
            Self::NotAllowed
            | Self::Systemctl { .. }
            | Self::HttpStatus { .. }
            | Self::NoAnswer { .. }
            | Self::ConnectionRefused { .. }
            | Self::ConnectionFailed { .. }
            | Self::InvalidAnswer { .. }
            | Self::TunnelStatus { .. }
            | Self::File { .. }
            | Self::NoApiKey { .. } => None,
        }
    }

    /// Describes an error of a file in the data folder.
    pub(crate) fn file(operation: FileOperation, file: &'static str, error: &io::Error) -> Self {
        Self::File {
            operation,
            file,
            error: error.to_string(),
        }
    }
}
