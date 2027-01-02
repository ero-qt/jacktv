mod apps;
mod environment;
mod leak_counter;
mod program;
mod public_page;
mod release;
mod vpn_server;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use testcontainers::{Container, GenericImage, core::ExecCommand};

pub use apps::{JACKUI_URL, TunnelStatus};
pub use environment::Environment;
pub use program::{ADMIN_NAME, ADMIN_PASSWORD, FAKE_CURL, PROGRAM_SOCKET, PROGRAM_URL, Program};
pub use public_page::{DOMAIN, PUBLIC_ADDRESS};
pub use release::{INSTALL_SCRIPT, release_file};
pub use vpn_server::{CLIENT_TUNNEL_ADDRESS, ECHO_PORT, EXIT_ADDRESS, WIREGUARD_PORT};

const NETWORK: &str = "jacktv-test";

pub const UNITS: [&str; 6] = [
    "jacktv-network",
    "jacktv-pod",
    "jacktv-vpn",
    "jacktv-postgres",
    "jacktv-jackett",
    "jacktv-jackui",
];

pub struct Output {
    pub status: i64,
    pub stdout: String,
    pub stderr: String,
}

/// Checks a condition every second and panics when it isn't true within the limit.
pub fn wait_until(what: &str, limit: Duration, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();

    while !condition() {
        assert!(start.elapsed() < limit, "timed out after {limit:?}: {what}");
        thread::sleep(Duration::from_secs(1));
    }
}

pub fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// Returns the values of all lines in a file of `deploy/` that start with `key`.
pub fn read_unit_values(unit: &str, key: &str) -> Vec<String> {
    fs::read_to_string(repo_path("deploy").join(unit))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(key))
        .map(str::to_owned)
        .collect()
}

/// Returns the images of all units in `deploy/`.
pub fn list_images() -> Vec<String> {
    fs::read_dir(repo_path("deploy"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .flat_map(|unit| read_unit_values(&unit, "Image="))
        .collect()
}

fn random_secret() -> String {
    fs::read_to_string("/proc/sys/kernel/random/uuid")
        .unwrap()
        .trim_end()
        .to_owned()
}

// runs Podman's CLI because testcontainers only builds with BuildKit, which Podman's Docker API
// doesn't have
pub fn build_image(containerfile: &str) -> GenericImage {
    let name = "localhost/jacktv-test";
    let tag = containerfile.trim_end_matches(".Containerfile");
    let socket =
        env::var("DOCKER_HOST").expect("DOCKER_HOST should have the URL of Podman's socket");

    let output = Command::new("podman")
        .args(["--remote", "--url", &socket, "build"])
        .args([
            "--tag",
            &format!("{name}:{tag}"),
            "--file",
            containerfile,
            ".",
        ])
        .current_dir(repo_path("crates/deployment/tests/environments"))
        .output()
        .expect("the podman command should start");
    assert!(
        output.status.success(),
        "can't build '{containerfile}': {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    GenericImage::new(name, tag)
}

fn run(container: &Container<GenericImage>, command: &str) -> Output {
    let mut result = container
        .exec(ExecCommand::new(["sh", "-c", command]))
        .unwrap_or_else(|error| panic!("can't run '{command}': {error}"));

    // reads the output first because the command only has an exit code after its output ends
    let stdout = result.stdout_to_vec().unwrap();
    let stderr = result.stderr_to_vec().unwrap();

    Output {
        status: result.exit_code().unwrap().unwrap(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

fn run_ok(container: &Container<GenericImage>, command: &str) -> String {
    let output = run(container, command);
    assert_eq!(
        output.status, 0,
        "'{command}' failed: {}{}",
        output.stdout, output.stderr
    );

    output.stdout.trim_end().to_owned()
}

// runs `ip` because `get_bridge_ip_address` looks for a network called `bridge`, the mode that Podman
// reports for each named network
fn read_address(container: &Container<GenericImage>) -> String {
    let interface = run_ok(container, "ip -json -4 address show dev eth0");
    let interface: Value = serde_json::from_str(&interface).unwrap();

    interface[0]["addr_info"][0]["local"]
        .as_str()
        .expect("eth0 should have an address")
        .to_owned()
}
