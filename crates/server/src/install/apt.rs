use std::{
    fs::File,
    io,
    os::unix::process::CommandExt,
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};

use rustix::fs::{FlockOperation, fcntl_lock};
use tokio::time::{sleep, timeout};

use super::{
    InstallError,
    command::start_error,
    ctrl_c::run_until_ctrl_c,
    requirements::{PODMAN, check_podman_candidate, describe_missing, has_program},
    terminal::{ask_to_install, can_ask},
};

/// Keeps changed config files because dpkg would otherwise ask about them.
const OPTIONS: [&str; 4] = [
    "--option",
    "Dpkg::Options::=--force-confdef",
    "--option",
    "Dpkg::Options::=--force-confold",
];

/// Default `PATH` of root. dpkg fails without `/usr/sbin`, which `su` without `-` leaves out.
const ROOT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Files that apt locks while it downloads the package lists and the packages.
const LISTS_LOCK: &str = "/var/lib/apt/lists/lock";
const ARCHIVES_LOCK: &str = "/var/cache/apt/archives/lock";

/// Longest wait for another program that installs packages.
const LOCK_LIMIT: Duration = Duration::from_secs(120);
const CHECK_INTERVAL: Duration = Duration::from_millis(500);

/// Installs missing packages with apt after a yes. Otherwise fails with the command for it.
pub(super) fn install_packages(packages: &[&str]) -> Result<(), InstallError> {
    let missing = describe_missing(packages);
    if !has_program("apt-get") {
        return Err(io::Error::other(missing).into());
    }
    if !can_ask() || !ask_to_install(packages)? {
        return Err(io::Error::other(format!(
            "{missing}\n\n\
             Install them with:\n\n\
             sudo apt-get update && sudo apt-get install --no-install-recommends {}",
            packages.join(" ")
        ))
        .into());
    }

    // leaves recommended packages out because the units are tested without them
    let arguments = [&["--yes", "--no-install-recommends"], packages].concat();
    run_until_ctrl_c(download(packages, &arguments))?.ok_or(InstallError::Canceled)??;

    // uses another process group because the terminal would otherwise send Ctrl+C to apt too and
    // leave the packages half installed
    let mut install = apt_get("install", &arguments)
        .process_group(0)
        .spawn()
        .map_err(|error| start_error("apt-get", &error))?;
    let end = run_until_ctrl_c(async {
        while install.try_wait()?.is_none() {
            sleep(CHECK_INTERVAL).await;
        }
        io::Result::Ok(())
    })?;
    if end.is_none() {
        eprintln!("The running installation finishes first");
        install.wait()?;
        return Err(InstallError::Interrupted);
    }

    check_status("install", install.wait())?;
    Ok(())
}

/// Downloads the packages in a separate step because Ctrl+C can safely stop a download.
async fn download(packages: &[&str], arguments: &[&str]) -> io::Result<()> {
    wait_for_lock(LISTS_LOCK).await;
    run_until_dropped("update", &[]).await?;
    if packages.contains(&PODMAN) {
        check_podman_candidate(&read_podman_policy()?)?;
    }

    wait_for_lock(ARCHIVES_LOCK).await;
    run_until_dropped("install", &[&["--download-only"], arguments].concat()).await
}

/// Waits until no other program locks the file because `DPkg::Lock::Timeout` only works for dpkg's
/// own lock. Returns after the limit too because `apt-get` then shows which program it is.
async fn wait_for_lock(path: &str) {
    if !is_locked(path) {
        return;
    }

    eprintln!("Waiting for another program that uses apt");
    let unlocked = async {
        while is_locked(path) {
            sleep(CHECK_INTERVAL).await;
        }
    };
    let _ = timeout(LOCK_LIMIT, unlocked).await;
}

fn is_locked(path: &str) -> bool {
    // the file doesn't exist before the first use of apt
    let Ok(file) = File::options().write(true).open(path) else {
        return false;
    };

    // closing the file removes the lock again
    fcntl_lock(&file, FlockOperation::NonBlockingLockExclusive).is_err()
}

/// Runs `apt-get` and stops it if the future is dropped.
async fn run_until_dropped(action: &str, arguments: &[&str]) -> io::Result<()> {
    let status = tokio::process::Command::from(apt_get(action, arguments))
        .kill_on_drop(true)
        .status()
        .await;
    check_status(action, status)
}

fn apt_get(action: &str, arguments: &[&str]) -> Command {
    let mut command = Command::new("apt-get");
    command
        .arg("--option")
        .arg(format!("DPkg::Lock::Timeout={}", LOCK_LIMIT.as_secs()))
        .args(OPTIONS)
        .arg(action)
        .args(arguments)
        .env("PATH", ROOT_PATH)
        .env("DEBIAN_FRONTEND", "noninteractive")
        // keeps Ubuntu's `needrestart` from asking about or restarting other services
        .env("NEEDRESTART_SUSPEND", "1")
        .stdin(Stdio::null());

    command
}

fn check_status(action: &str, status: io::Result<ExitStatus>) -> io::Result<()> {
    let status = status.map_err(|error| start_error("apt-get", &error))?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "'apt-get {action}' failed ({status})"
        )));
    }

    Ok(())
}

fn read_podman_policy() -> io::Result<String> {
    let output = Command::new("apt-cache")
        .args(["policy", PODMAN])
        // turns translations off because `check_podman_candidate` reads the English output
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| start_error("apt-cache", &error))?;

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
