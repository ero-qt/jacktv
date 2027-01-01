use std::{
    io::{self, ErrorKind},
    path::Path,
};

use super::{
    InstallError,
    apt::install_packages,
    command::{run, run_ok},
};

/// Name of the program and of its package.
pub(super) const PODMAN: &str = "podman";

/// Programs with the packages that they belong to on Debian and Ubuntu.
///
/// Podman only recommends `catatonit`, which it needs for pods, and `nftables`, which it needs for
/// networks. Leaves out packages that the others depend on, like `crun` and `netavark`.
const PROGRAMS: [(&str, &str); 5] = [
    (PODMAN, PODMAN),
    ("catatonit", "catatonit"),
    // has the full path because `su` without `-` leaves `/usr/sbin` out of `PATH`
    ("/usr/sbin/nft", "nftables"),
    ("pkaction", "polkitd"),
    ("curl", "curl"),
];
/// Package with the certificate authorities that `curl` trusts.
const CERTIFICATES: &str = "ca-certificates";
const CERTIFICATES_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// Oldest major and minor version of Podman that the units work with.
const OLDEST_PODMAN: (u32, u32) = (5, 4);

/// Checks that everything exists that `jacktv install` and the units need. Offers to install
/// missing packages and returns whether it has installed any.
pub(super) fn meet_requirements() -> Result<bool, InstallError> {
    // doesn't offer the package because the units need systemd as the running init system
    if !has_program("systemctl") {
        return Err(io::Error::other("'jacktv install' needs systemd").into());
    }

    let missing = find_missing_packages();
    // checks the version before the question because apt can't replace an old Podman
    if !missing.contains(&PODMAN) {
        check_podman_version(&run_ok(PODMAN, &["--version"])?)?;
    }
    if missing.is_empty() {
        return Ok(false);
    }

    install_packages(&missing)?;

    let missing = find_missing_packages();
    if !missing.is_empty() {
        return Err(io::Error::other(describe_missing(&missing)).into());
    }
    check_podman_version(&run_ok(PODMAN, &["--version"])?)?;
    Ok(true)
}

pub(super) fn has_program(program: &str) -> bool {
    !run(program, &["--version"]).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

pub(super) fn describe_missing(packages: &[&str]) -> String {
    format!(
        "'jacktv install' needs these packages: {}",
        packages.join(", ")
    )
}

fn find_missing_packages() -> Vec<&'static str> {
    let mut missing: Vec<_> = PROGRAMS
        .into_iter()
        .filter(|(program, _)| !has_program(program))
        .map(|(_, package)| package)
        .collect();
    if !Path::new(CERTIFICATES_FILE).exists() {
        missing.push(CERTIFICATES);
    }

    missing
}

/// Checks the output of `podman --version`.
fn check_podman_version(output: &str) -> io::Result<()> {
    let version = output.split_whitespace().last().unwrap_or_default();
    if read_version(version).is_some_and(|version| version >= OLDEST_PODMAN) {
        return Ok(());
    }

    let (major, minor) = OLDEST_PODMAN;
    Err(io::Error::other(format!(
        "'jacktv install' needs Podman {major}.{minor} or newer, got '{version}'"
    )))
}

/// Checks the version that apt would install in the output of `apt-cache policy podman`. Accepts an
/// output without a version because `apt-get install` then shows why there is none.
pub(super) fn check_podman_candidate(output: &str) -> io::Result<()> {
    let candidate = output
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("Candidate: "))
        .unwrap_or_default();
    // removes the epoch of versions like `4:4.6.2-1`
    let version = candidate
        .split_once(':')
        .map_or(candidate, |(_, version)| version);
    if read_version(version).is_none_or(|version| version >= OLDEST_PODMAN) {
        return Ok(());
    }

    let (major, minor) = OLDEST_PODMAN;
    Err(io::Error::other(format!(
        "'jacktv install' needs Podman {major}.{minor} or newer, but apt only has '{candidate}'"
    )))
}

fn read_version(version: &str) -> Option<(u32, u32)> {
    let (major, rest) = version.split_once('.')?;
    // ignores a suffix like `-rc1`
    let minor = rest.split(|c: char| !c.is_ascii_digit()).next()?;

    Some((major.parse().ok()?, minor.parse().ok()?))
}

#[cfg(test)]
mod tests {
    mod podman_candidate;
    mod podman_version;
}
