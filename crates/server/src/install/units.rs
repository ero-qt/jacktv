use std::{fs, io, net::Ipv4Addr, os::unix::fs::MetadataExt, path::Path, process::Stdio};

use tokio::process::Command;

use super::{
    PUBLIC_IP, Print,
    command::{run, run_ok, start_error},
    deploy_files::{find_images, installed_path, list_images},
    server_address::read_address,
};

/// Path of the program in `jacktv.service`.
const PROGRAM: &str = "/usr/local/bin/jacktv";

pub(super) const CADDY: &str = "jacktv-caddy";
const JACKTV: &str = "jacktv";
pub(super) const JACKUI: &str = "jacktv-jackui";
const NETWORK_UNIT: &str = "jacktv-network";
/// Value of `NetworkName` in `jacktv.network`.
const NETWORK: &str = "jacktv";

/// Microseconds that a file's change time can be too early because Linux reads it from a clock
/// that can advance in steps of 10 ms.
const CHANGE_TIME_ERROR: i64 = 10_000;

/// Units that only run after the VPN test, with the files that they read when they start.
const TESTED_UNITS: [(&str, &[&str]); 5] = [
    ("jacktv-pod", &["jacktv.pod"]),
    (
        "jacktv-vpn",
        &["jacktv-vpn.container", "jacktv-vpn-rules.txt"],
    ),
    ("jacktv-postgres", &["jacktv-postgres.container"]),
    ("jacktv-jackett", &["jacktv-jackett.container"]),
    (JACKUI, &["jacktv-jackui.container"]),
];

pub(super) async fn pull_missing_images() -> io::Result<()> {
    for image in list_images()? {
        if run("podman", &["image", "exists", &image])?
            .status
            .success()
        {
            continue;
        }

        // shows Podman's progress, which goes to standard error
        let status = Command::new("podman")
            .args(["pull", &image])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|error| start_error("podman", &error))?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "can't pull the image '{image}' ({status})"
            )));
        }
    }

    Ok(())
}

/// Removes the images that the units don't use anymore. Ignores errors because Podman keeps an image
/// that another container uses.
pub(super) fn remove_unused_images(images: &[String], print: Print) {
    if images.is_empty() {
        return;
    }
    // reads the units from systemd because a drop-in can still have an old image
    let units = TESTED_UNITS.map(|(unit, _)| unit);
    let Ok(text) = run_ok("systemctl", &[["cat", CADDY].as_slice(), &units].concat()) else {
        return;
    };
    // compares the IDs because 2 names can belong to the same image
    let used_ids: Vec<_> = find_images(&text)
        .filter_map(|image| read_image_id(&image))
        .collect();

    for image in images {
        if read_image_id(image).is_some_and(|id| !used_ids.contains(&id))
            && run_ok("podman", &["image", "rm", "--no-prune", image]).is_ok()
        {
            print(&format!("Removed the old image '{image}'."));
        }
    }
}

/// Returns `None` if the image doesn't exist.
fn read_image_id(image: &str) -> Option<String> {
    run_ok(
        "podman",
        &["image", "inspect", "--format", "{{.Id}}", image],
    )
    .ok()
}

/// Creates the folders in `/run` and lets systemd read the units again.
pub(super) fn load_units() -> io::Result<()> {
    run_ok("systemd-tmpfiles", &["--create", "50-jacktv.conf"])?;
    run_ok("systemctl", &["daemon-reload"])?;
    Ok(())
}

/// Stops the VPN and the apps if one of them runs with an old unit or JackUI runs with an old env
/// file. `jacktv` stops too because it starts them again after the VPN test.
pub(super) fn stop_outdated_apps(jackui_env_file: &Path, print: Print) -> io::Result<()> {
    // looks at the network itself because its unit keeps a network that exists
    let is_network_outdated = match read_network_time()? {
        Some(time) => was_changed_after(time, &["jacktv.network"])?,
        None => false,
    };
    let mut is_outdated = is_network_outdated;
    for (unit, files) in TESTED_UNITS {
        if let Some(start) = read_start_time(unit)? {
            is_outdated |= was_changed_after(start, files)?;
        }
    }
    if let Some(start) = read_start_time(JACKUI)? {
        is_outdated |= read_change_time(jackui_env_file)? >= start;
    }
    if !is_outdated {
        return Ok(());
    }

    print("Stopping the VPN and the apps because their units or settings have changed.");
    // stops `jacktv` first because it would otherwise start the VPN again
    run_ok("systemctl", &["stop", JACKTV])?;
    let units = TESTED_UNITS.map(|(unit, _)| unit);
    run_ok(
        "systemctl",
        &[["stop", NETWORK_UNIT].as_slice(), &units].concat(),
    )?;

    if is_network_outdated {
        run_ok("podman", &["network", "rm", NETWORK])?;
    }
    Ok(())
}

/// Returns the time when Podman created the network, in microseconds since 1970. Returns `None`
/// if the network doesn't exist.
fn read_network_time() -> io::Result<Option<i64>> {
    let created = run(
        "podman",
        &[
            "network",
            "inspect",
            "--format",
            "{{.Created.UnixMicro}}",
            NETWORK,
        ],
    )?;

    Ok(String::from_utf8_lossy(&created.stdout).trim().parse().ok())
}

/// Checks whether Caddy is off or runs with an old unit, `Caddyfile` or env file.
pub(super) fn is_caddy_outdated(env_file: &Path) -> io::Result<bool> {
    let Some(start) = read_start_time(CADDY)? else {
        return Ok(true);
    };

    Ok(read_change_time(env_file)? >= start
        || was_changed_after(start, &["jacktv-caddy.container", "Caddyfile"])?)
}

/// Starts `jacktv` and lets it start at boot. Only restarts it for a new program, unit or address
/// because the VPN test stops the apps after each start.
pub(super) fn start_jacktv(public_ip: Ipv4Addr, print: Print) -> io::Result<()> {
    run_ok("systemctl", &["enable", JACKTV])?;

    if is_jacktv_outdated(public_ip)? {
        restart(JACKTV, print)?;
    }
    Ok(())
}

fn is_jacktv_outdated(public_ip: Ipv4Addr) -> io::Result<bool> {
    let Some(start) = read_start_time(JACKTV)? else {
        return Ok(true);
    };

    Ok(read_change_time(Path::new(PROGRAM))? >= start
        || was_changed_after(start, &["jacktv.service"])?
        || read_running_address()? != Some(public_ip))
}

/// Restarts a unit or starts it if it's off.
pub(super) fn restart(unit: &str, print: Print) -> io::Result<()> {
    run_ok("systemctl", &["restart", unit])?;
    print(&format!("Started '{unit}'."));
    Ok(())
}

/// Returns the address that the running `jacktv` has read from the env file.
fn read_running_address() -> io::Result<Option<Ipv4Addr>> {
    let process = read_property(JACKTV, "MainPID")?;
    // is empty if the process ends before this
    let variables = fs::read(format!("/proc/{process}/environ")).unwrap_or_default();

    Ok(String::from_utf8_lossy(&variables)
        .split('\0')
        .find_map(|variable| variable.strip_prefix(PUBLIC_IP)?.strip_prefix('='))
        .and_then(read_address))
}

/// Returns the time when a unit started, in microseconds since 1970. Returns `None` if the unit is
/// off.
fn read_start_time(unit: &str) -> io::Result<Option<i64>> {
    if matches!(
        read_property(unit, "ActiveState")?.as_str(),
        "" | "inactive" | "failed"
    ) {
        return Ok(None);
    }

    // uses `busctl` because `systemctl` only prints full seconds as a number
    let escaped_unit = unit.replace('-', "_2d");
    let time = run_ok(
        "busctl",
        &[
            "get-property",
            "org.freedesktop.systemd1",
            &format!("/org/freedesktop/systemd1/unit/{escaped_unit}_2eservice"),
            "org.freedesktop.systemd1.Unit",
            "InactiveExitTimestamp",
        ],
    )?;
    // the output starts with the type of the value, for example `t 1767225600000000`
    Ok(time
        .trim_end()
        .strip_prefix("t ")
        .and_then(|time| time.parse().ok()))
}

fn read_property(unit: &str, property: &str) -> io::Result<String> {
    let value = run_ok(
        "systemctl",
        &["show", "--property", property, "--value", unit],
    )?;

    Ok(value.trim_end().to_owned())
}

fn was_changed_after(time: i64, files: &[&str]) -> io::Result<bool> {
    for file in files {
        if read_change_time(&installed_path(file))? >= time {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Returns the time when a file got its content, name or access, in microseconds since 1970.
/// Adds `CHANGE_TIME_ERROR` so that a new file never looks too old. The modification time isn't
/// enough because a moved file keeps its old modification time.
fn read_change_time(path: &Path) -> io::Result<i64> {
    fs::metadata(path)
        .map(|metadata| {
            metadata.ctime() * 1_000_000 + metadata.ctime_nsec() / 1000 + CHANGE_TIME_ERROR
        })
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("can't read '{}': {error}", path.display()),
            )
        })
}

#[cfg(test)]
mod tests {
    mod deploy_files;
}
