mod private_values;

use std::{env::consts::ARCH, fs, io, path::Path, time::SystemTime};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    Settings, System,
    apps::{JACKETT_UNIT, JACKUI_UNIT, POSTGRES_UNIT},
    cause::Cause,
    system::short_name,
    vpn::{Failure, VPN_UNIT, VpnStatus},
};
use private_values::PrivateValues;

const LOG_LINES: usize = 50;
/// Units that write a log file when they stop.
const LOGGED_UNITS: [&str; 4] = [VPN_UNIT, JACKETT_UNIT, POSTGRES_UNIT, JACKUI_UNIT];

/// Writes the text that an admin can copy to report a failed run.
pub(crate) async fn write(
    status: &VpnStatus,
    failure: &Failure,
    settings: &Settings,
    system: &impl System,
) -> String {
    let mut lines = vec![format!("jacktv {}", env!("CARGO_PKG_VERSION"))];
    if let Some(name) = system.read_os_release().ok().and_then(read_system_name) {
        lines.push(format!("system: {name}"));
    }
    if let Ok(version) = system.show_podman_version().await
        && let Some(version) = version.trim().strip_prefix("podman version ")
    {
        lines.push(format!("Podman: {version}"));
    }
    lines.push(format!("processor: {ARCH}"));
    lines.push(String::new());

    let cause = failure.cause();
    let private_values = PrivateValues::read(settings, status);
    if let Some(step) = status.failed_step() {
        lines.push(format!("failed step: {}", to_text(&step.name)));
        if let Some(action) = step.action {
            lines.push(format!("command: {}", action.command(settings.jackui)));
        }
    }
    lines.push(format!("reason: {}", to_text(&json!(failure)["reason"])));
    if let Some(cause) = cause {
        lines.push(format!(
            "cause: {}",
            describe_cause(cause, private_values.as_ref().ok())
        ));
    }
    lines.push(String::new());

    for step in &status.steps {
        if step.milliseconds > 0 || step.action.is_some() {
            let [name, state] = [to_text(&step.name), to_text(&step.state)];
            let (seconds, rest) = (step.milliseconds / 1000, step.milliseconds % 1000);
            lines.push(format!("{name}: {state}, {seconds}.{rest:03} s"));
        }
    }

    for unit in find_units(status, cause) {
        lines.push(String::new());
        match &private_values {
            Ok(private_values) => {
                lines.push(format!("log of {unit}:"));
                lines.push(read_log(unit, status, settings, private_values));
            }
            // private values could be in the log if they are unknown
            Err(file) => lines.push(format!(
                "log of {unit}: left out because jacktv can't read '{file}'"
            )),
        }
    }

    lines.join("\n") + "\n"
}

/// Finds the units of the failed action and of the cause that have a log file.
fn find_units<'a>(status: &VpnStatus, cause: Option<&'a Cause>) -> Vec<&'a str> {
    let action = status.failed_step().and_then(|step| step.action);
    let mut units: Vec<&str> = action
        .and_then(|action| action.unit())
        .into_iter()
        .collect();

    if let Some(unit) = cause.and_then(Cause::unit)
        && !units.contains(&unit)
        && LOGGED_UNITS.map(short_name).contains(&unit)
    {
        units.push(unit);
    }

    units
}

fn read_log(
    unit: &str,
    status: &VpnStatus,
    settings: &Settings,
    private_values: &PrivateValues,
) -> String {
    let start = status
        .unit_starts
        .iter()
        .find_map(|(name, start)| (*name == unit).then_some(*start));
    let log =
        start.map(|start| read_new_file(&settings.log_dir.join(format!("{unit}.log")), start));

    match log {
        Some(Ok(Some(log))) => select_lines(&private_values.replace_in(&log)),
        Some(Err(error)) => format!("can't read the log: {error}"),
        _ => "no log from this run".to_owned(),
    }
}

/// Reads a file that was written after `start`. An older file can have values from a WireGuard file
/// that has been replaced since then.
fn read_new_file(path: &Path, start: SystemTime) -> io::Result<Option<String>> {
    if fs::metadata(path)?.modified()? < start {
        return Ok(None);
    }

    Ok(Some(String::from_utf8_lossy(&fs::read(path)?).into_owned()))
}

/// Returns the last lines that have a letter or digit. Skips all others because Gluetun prints a
/// picture of 34 lines when it stops.
fn select_lines(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| {
            let message = line.split_once("]: ").map_or(*line, |(_, message)| message);
            message.contains(char::is_alphanumeric)
        })
        .collect();

    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

fn read_system_name(os_release: String) -> Option<String> {
    let name = os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;

    Some(name.trim_matches('"').to_owned())
}

/// Returns the type of the cause and its values, like `exit_code code=1 unit="jacktv-vpn"`. Leaves
/// out the text of an error if the private values in it are unknown.
fn describe_cause(cause: &Cause, private_values: Option<&PrivateValues>) -> String {
    let cause = json!(cause);
    let values = cause
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, value)| *name != "type" && !value.is_null())
        .filter_map(|(name, value)| match value {
            // only replaces values in errors because a short password can be part of a unit's name
            Value::String(error) if name == "error" => {
                let error = private_values?.replace_in(error);
                Some(format!(" {name}={}", json!(error)))
            }
            _ => Some(format!(" {name}={value}")),
        });

    to_text(&cause["type"]) + &values.collect::<String>()
}

fn to_text(value: &impl Serialize) -> String {
    match json!(value) {
        Value::String(text) => text,
        value => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    mod log_lines;
    mod private_values;
}
