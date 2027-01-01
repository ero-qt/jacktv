use std::io::{self, ErrorKind};

use super::command::{run, run_ok};

/// Programs with the packages that they belong to on Debian and Ubuntu.
const PROGRAMS: [(&str, &str); 4] = [
    ("podman", "podman"),
    ("systemctl", "systemd"),
    ("curl", "curl"),
    ("pkaction", "polkitd"),
];
/// Oldest major and minor version of Podman that the units work with.
const OLDEST_PODMAN: (u32, u32) = (5, 4);

/// Checks that all programs exist that `jacktv install` and the units need.
pub(super) fn check_requirements() -> io::Result<()> {
    let missing: Vec<_> = PROGRAMS
        .into_iter()
        .filter(|(program, _)| {
            run(program, &["--version"]).is_err_and(|error| error.kind() == ErrorKind::NotFound)
        })
        .map(|(_, package)| package)
        .collect();
    if !missing.is_empty() {
        return Err(io::Error::other(format!(
            "'jacktv install' needs these packages: {}",
            missing.join(", ")
        )));
    }

    check_podman_version(&run_ok("podman", &["--version"])?)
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

fn read_version(version: &str) -> Option<(u32, u32)> {
    let (major, rest) = version.split_once('.')?;
    // ignores a suffix like `-rc1`
    let minor = rest.split(|c: char| !c.is_ascii_digit()).next()?;

    Some((major.parse().ok()?, minor.parse().ok()?))
}

#[cfg(test)]
mod tests {
    mod podman_version;
}
