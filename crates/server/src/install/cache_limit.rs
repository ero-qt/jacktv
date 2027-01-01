use std::{io, path::Path};

use rustix::fs::statvfs;

use super::{
    Print,
    command::{command_error, run, run_ok},
    owned_folder::OwnedFolder,
    print_change,
    requirements::PODMAN,
    settings_files::{JACKUI_ENV_FILE, PRIVATE_MODE, SettingsFile},
    units::JACKUI,
};

/// Variable for the size of JackUI's cache in GiB. JackUI doesn't limit the cache if the value is
/// missing or isn't a whole number from 1 on.
pub(crate) const CACHE_LIMIT: &str = "JACKUI_STREAM_MAX_GB";

const MIN_LIMIT: u64 = 10;
const MAX_LIMIT: u64 = 50;

pub(super) const GIB: u64 = 1 << 30;

/// Adds the limit of JackUI's cache to `jackui.env` if it doesn't have one.
pub(super) fn limit_cache(
    data_dir: &OwnedFolder,
    find_free_bytes: impl FnOnce() -> io::Result<u64>,
    print: Print,
) -> io::Result<()> {
    let text = data_dir.read(JACKUI_ENV_FILE)?;
    let mut file = SettingsFile::new(JACKUI_ENV_FILE, PRIVATE_MODE, text);
    if file.value(CACHE_LIMIT).is_some() {
        return Ok(());
    }

    let free_gib = find_free_bytes()? / GIB;
    let limit = calculate_limit(free_gib);
    file.complete(CACHE_LIMIT, || Ok(limit.to_string()))?;
    data_dir.write(file.name, &file.text, file.mode)?;

    print_change(&file, &data_dir.path(file.name), print);
    if free_gib < 2 * MIN_LIMIT {
        print(&format!(
            "Only {free_gib} GB is available for JackUI's cache. It can use up to {limit} GB."
        ));
    }
    Ok(())
}

/// Returns half of the free space within `MIN_LIMIT` and `MAX_LIMIT`.
pub(super) fn calculate_limit(free_gib: u64) -> u64 {
    (free_gib / 2).clamp(MIN_LIMIT, MAX_LIMIT)
}

/// Returns the free space of the file system with Podman's volumes, which has JackUI's cache. Counts
/// the space that the cache uses already as free.
pub(super) fn find_free_volume_bytes() -> io::Result<u64> {
    let output = run_ok(PODMAN, &["info", "--format", "{{.Store.VolumePath}}"])?;
    let path = output.trim_end();

    let file_system = statvfs(path).map_err(|error| {
        io::Error::other(format!("can't read the free space of '{path}': {error}"))
    })?;
    Ok(file_system.f_bavail * file_system.f_frsize + read_cache_bytes()?)
}

fn read_cache_bytes() -> io::Result<u64> {
    let filter = format!("name=^{JACKUI}$");
    let arguments = [
        "volume",
        "ls",
        "--filter",
        &filter,
        "--format",
        "{{.Mountpoint}}",
    ];
    let output = run_ok(PODMAN, &arguments)?;
    let volume = output.trim_end();

    // the volume and the folder don't exist before JackUI's first start
    let cache = Path::new(volume).join("streams");
    if volume.is_empty() || !cache.is_dir() {
        return Ok(0);
    }
    read_folder_bytes(&cache)
}

pub(super) fn read_folder_bytes(folder: &Path) -> io::Result<u64> {
    let output = run("du", &["-s", "-B1", &folder.to_string_lossy()])?;

    // ignores the exit code because `du` fails if JackUI removes a file at the same time
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .and_then(|bytes| bytes.parse().ok())
        .ok_or_else(|| command_error("du", &output))
}
