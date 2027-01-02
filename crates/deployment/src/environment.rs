use std::{
    sync::{Mutex, PoisonError},
    thread,
    time::Duration,
};

use testcontainers::{
    Container, ContainerRequest, CopyTargetOptions, GenericImage, ImageExt, TestcontainersError,
    core::{ExecCommand, Mount},
    runners::SyncRunner,
};

use super::{
    NETWORK, Output, list_images, public_page::read_caddyfile_with_pebble, random_secret,
    read_address, repo_path, run, run_ok, vpn_server::VpnServer, wait_until,
};

// only lets 1 environment pull at a time because all environments share the volume with the images
static PULL_LOCK: Mutex<()> = Mutex::new(());

// only lets 1 environment create its container at a time because Podman can fail with
// `volume already exists` when 2 containers create the volume with the images at once
static CREATE_LOCK: Mutex<()> = Mutex::new(());

/// Folder with `root-slice.conf`, which turns the memory controller off.
const ROOT_SLICE_DIR: &str = "/etc/systemd/system/-.slice.d";

/// A server that runs systemd and has jacktv's units installed.
pub struct Environment {
    pub(super) container: Container<GenericImage>,
    pub vpn_server: VpnServer,
    pub control_key: String,
    pub admin_password: String,
    pub jackett_api_key: String,
}

impl Environment {
    /// Boots the server and starts all apps.
    pub fn start(image: &GenericImage) -> Self {
        let environment = Self::boot(image);
        environment.start_apps();

        environment
    }

    /// Boots the server without starting a unit.
    pub fn boot(image: &GenericImage) -> Self {
        Self::boot_container(image.clone().into())
    }

    pub(super) fn boot_container(container: ContainerRequest<GenericImage>) -> Self {
        let vpn_server = VpnServer::start();
        let control_key = random_secret();
        let admin_password = random_secret();
        let database_password = random_secret();
        let jwt_secret = random_secret();
        let jackett_api_key = random_secret();

        let vpn_env = format!(
            r#"HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={{"auth":"apikey","apikey":"{control_key}"}}"#
        );
        let postgres_env = format!("POSTGRES_PASSWORD={database_password}\n");
        let jackui_env = format!(
            "JACKUI_PG_PASSWORD={database_password}\n\
             JACKUI_ADMIN_PASSWORD={admin_password}\n\
             JACKUI_JWT_SECRET={jwt_secret}\n\
             JACKETT_API_KEY={jackett_api_key}\n"
        );

        let create_lock = CREATE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let container = container
            .with_network(NETWORK)
            .with_privileged(true)
            .with_mount(Mount::volume_mount(
                "jacktv-test-images",
                "/var/lib/shared-images",
            ))
            .with_copy_to("/etc/containers/systemd", repo_path("deploy"))
            .with_copy_to(
                "/etc/containers/systemd/Caddyfile",
                read_caddyfile_with_pebble(),
            )
            .with_copy_to(settings_file("vpn.env"), vpn_env)
            .with_copy_to(settings_file("postgres.env"), postgres_env)
            .with_copy_to(settings_file("jackui.env"), jackui_env)
            .with_copy_to(
                settings_file("jackett_api_key.txt").with_mode(0o644),
                jackett_api_key.clone(),
            )
            .with_copy_to(
                settings_file("wireguard/wg0.conf"),
                vpn_server.client_config(),
            )
            .start()
            .expect("the environment should start");
        drop(create_lock);

        let environment = Self {
            container,
            vpn_server,
            control_key,
            admin_password,
            jackett_api_key,
        };
        environment.run_ok("chmod 700 /var/lib/jacktv");
        environment.wait_for_systemd();
        // stops Caddy's restarts because Caddy can't start without `/etc/jacktv/env`
        environment.run_ok("systemctl stop jacktv-caddy; systemctl reset-failed");
        environment.occupy_root_cgroup();
        environment.start_leak_counter();
        environment.pull_missing_images();

        environment
    }

    pub fn address(&self) -> String {
        read_address(&self.container)
    }

    pub fn run(&self, command: &str) -> Output {
        run(&self.container, command)
    }

    pub fn run_ok(&self, command: &str) -> String {
        run_ok(&self.container, command)
    }

    /// Adds the user `jacktv`, its folders in `/run` and the polkit rule that lets it start the
    /// units.
    pub fn add_jacktv_user(&self) {
        self.run_ok(
            "useradd --system jacktv
             chown -R jacktv: /var/lib/jacktv
             install -D -m 644 /etc/containers/systemd/50-jacktv.conf /etc/tmpfiles.d/50-jacktv.conf
             systemd-tmpfiles --create 50-jacktv.conf
             install -m 644 /etc/containers/systemd/50-jacktv.rules /etc/polkit-1/rules.d
             systemctl restart polkit",
        );
    }

    pub fn run_as(&self, user: &str, command: &str) -> Output {
        self.run(&format!("runuser -u {user} -- {command}"))
    }

    pub fn unit_state(&self, unit: &str) -> String {
        self.run_ok(&format!(
            "systemctl show --property ActiveState --value {unit}"
        ))
    }

    pub fn containers(&self) -> Vec<String> {
        self.run_ok("podman ps --all --format '{{.Names}}'")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn wait_for_systemd(&self) {
        wait_until("systemd boots", Duration::from_secs(60), || {
            let output = self.run("systemctl is-system-running --wait");

            // accepts `degraded` because units like the debugfs mount can't work in a container
            matches!(output.stdout.trim_end(), "running" | "degraded")
        });
    }

    // keeps a process in the root cgroup because Podman turns on the controllers that root-slice.conf
    // disables whenever the root cgroup is empty
    pub(super) fn occupy_root_cgroup(&self) {
        self.run_ok("sleep infinity > /dev/null 2>&1 &");
    }

    /// Runs a command while systemd can limit the memory of each unit that starts.
    ///
    /// Moves all processes out of the root cgroup because Linux only lets a cgroup without processes
    /// turn on controllers for its children. `run` only works again after all controllers are off.
    pub fn run_with_memory_limits(&self, command: &str) -> Output {
        self.run(&format!(
            "cd /sys/fs/cgroup && mkdir test && mkdir /run/unused || exit
             move_processes() {{
                 for process in $(cat $1/cgroup.procs); do
                     echo $process > $2/cgroup.procs
                 done 2> /dev/null
             }}

             move_processes . test
             mv {ROOT_SLICE_DIR}/root-slice.conf /run/unused
             systemctl daemon-reload
             ({command})
             status=$?

             mv /run/unused/root-slice.conf {ROOT_SLICE_DIR}
             systemctl daemon-reload
             find . -name cgroup.subtree_control -printf '%d %p\n' | sort -rn \
                 | while read -r _ file; do
                 for controller in $(cat $file); do echo -$controller > $file; done
             done
             move_processes test .
             exit $status"
        ))
    }

    fn print_logs(&self) -> Result<(), TestcontainersError> {
        let mut result = self.container.exec(ExecCommand::new([
            "sh",
            "-c",
            "systemctl status --no-pager --full 'jacktv-*'
             journalctl --no-pager --lines 200 --unit 'jacktv-*'",
        ]))?;
        println!("{}", String::from_utf8_lossy(&result.stdout_to_vec()?));

        Ok(())
    }

    fn pull_missing_images(&self) {
        let _lock = PULL_LOCK.lock().unwrap_or_else(PoisonError::into_inner);

        for image in list_images() {
            self.run_ok(&format!(
                "podman image exists {image} || podman --root /var/lib/shared-images pull --quiet {image}"
            ));
        }
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        if thread::panicking() {
            // ignores errors because a second panic would abort the other tests
            let _ = self.print_logs();
        }
    }
}

fn settings_file(name: &str) -> CopyTargetOptions {
    CopyTargetOptions::new(format!("/var/lib/jacktv/{name}")).with_mode(0o600)
}
