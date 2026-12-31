use std::{env, process::Command, time::Duration};

use testcontainers::{Container, CopyTargetOptions, GenericImage, ImageExt};

use super::{
    Environment, Output,
    public_page::PUBLIC_ADDRESS,
    repo_path,
    vpn_server::{EXIT_ADDRESS, start_whoami_server},
    wait_until,
};

pub(crate) const PROGRAM: &str = "/usr/local/bin/jacktv";
pub const PROGRAM_SOCKET: &str = "/run/jacktv-socket/jacktv.sock";
pub const PROGRAM_URL: &str = "http://localhost";

/// File with the path of the terminal that runs `jacktv install`.
const TERMINAL_PATH_FILE: &str = "/tmp/terminal";
const TERMINAL_OUTPUT_FILE: &str = "/tmp/terminal-output";

pub const ADMIN_NAME: &str = "ada";
pub const ADMIN_PASSWORD: &str = "long enough password";

/// The running `jacktv` program and the session of its admin.
pub struct Program<'a> {
    pub(super) environment: &'a Environment,
    pub(super) url: String,
    pub(super) curl_options: String,
    pub(super) cookie: String,
    // keeps the container running because it stops when the value is dropped
    pub(super) _whoami_server_or_pebble: Container<GenericImage>,
}

impl Environment {
    /// Boots the server with the release build of `jacktv` and without a WireGuard file.
    pub fn boot_with_program(image: &GenericImage) -> Self {
        build_program();

        let target = CopyTargetOptions::new(PROGRAM).with_mode(0o755);
        let environment = Self::boot_container(
            image
                .clone()
                .with_copy_to(target, repo_path("target/release/jacktv")),
        );
        environment.add_jacktv_user();
        environment.run_ok("rm /var/lib/jacktv/wireguard/wg0.conf");

        environment
    }

    /// Boots the server with the release build of `jacktv` and without its user and files.
    pub fn boot_before_install(image: &GenericImage) -> Self {
        let environment = Self::boot_with_program(image);
        environment.run_ok("userdel jacktv; rm -r /var/lib/jacktv");

        environment
    }

    pub fn run_install_as(&self, user: &str) -> Output {
        self.run_as(
            user,
            &format!("{} --public-ip {PUBLIC_ADDRESS}", install_command()),
        )
    }

    pub fn run_install_without_terminal(&self, options: &str) -> Output {
        self.run(&format!("{} {options}", install_command()))
    }

    /// Runs `jacktv install` in a terminal with a pipe as its standard input and types `keys` at the
    /// question. The standard output has everything that the terminal shows.
    pub fn run_install_in_terminal(&self, keys: &str) -> Output {
        // types when the terminal is in raw mode because Ctrl+C would otherwise stop the shell
        self.run(&format!(
            "rm -f {TERMINAL_PATH_FILE}
             {{
                 timeout 30 sh -c 'until stty --file $(cat {TERMINAL_PATH_FILE}) --all \
                     | grep -q -e -isig; do sleep 0.1; done' 2> /dev/null
                 printf '{keys}'
             }} | timeout 60 script --quiet --flush --return \
                 --command 'tty > {TERMINAL_PATH_FILE}; echo script | {}' /dev/null",
            install_command()
        ))
    }

    /// Runs `jacktv install` with these options in a terminal and doesn't type anything.
    pub fn run_install_without_answers(&self, options: &str) -> Output {
        self.run(&format!(
            "timeout 20 script --quiet --return --command '{} {options}' /dev/null < /dev/null",
            install_command()
        ))
    }

    /// Runs `jacktv install` with these options in a terminal. Types the output of `command` when
    /// `jacktv` waits for the DNS record.
    pub fn run_install_while_waiting(&self, options: &str, command: &str) -> Output {
        self.run(&format!(
            "echo > {TERMINAL_OUTPUT_FILE}
             {{
                 timeout 30 sh -c 'until grep -q Waiting {TERMINAL_OUTPUT_FILE}; do sleep 0.1; done'
                 {command}
             }} | timeout 60 script --quiet --flush --return --command '{} {options}' /dev/null \
                 > {TERMINAL_OUTPUT_FILE}
             status=$?
             cat {TERMINAL_OUTPUT_FILE}
             exit $status",
            install_command()
        ))
    }

    /// Starts `jacktv` as its own user and creates the admin.
    pub fn start_program(&self) -> Program<'_> {
        let whoami_server = start_whoami_server(self.container.id());
        self.route_exit_address();

        self.run_program_as_unit("jacktv");
        self.wait_for_program();
        let curl_options = format!("--unix-socket {PROGRAM_SOCKET}");

        Program {
            environment: self,
            url: PROGRAM_URL.to_owned(),
            cookie: self.create_admin(PROGRAM_URL, &curl_options),
            curl_options,
            _whoami_server_or_pebble: whoami_server,
        }
    }

    /// Runs `jacktv` as its own user in a temporary unit.
    pub fn run_program_as_unit(&self, unit: &str) {
        // starts the program through `ld.so` because a build from NixOS has another loader path
        self.run_ok(&format!(
            "systemd-run --unit {unit} --uid jacktv --setenv JACKTV_PUBLIC_IP={} \
             /usr/bin/ld.so {PROGRAM}",
            self.address()
        ));
    }

    /// Sends the replies to requests from the VPN back through the VPN server.
    pub(crate) fn route_exit_address(&self) {
        self.run_ok(&format!(
            "ip route replace {EXIT_ADDRESS} via {}",
            self.vpn_server.address
        ));
    }

    pub(crate) fn wait_for_program(&self) {
        wait_until("jacktv answers", Duration::from_secs(30), || {
            self.run(&format!(
                "curl -fsS --unix-socket {PROGRAM_SOCKET} -o /dev/null {PROGRAM_URL}"
            ))
            .status
                == 0
        });
    }

    pub fn program_log(&self) -> String {
        self.run_ok("journalctl --no-pager --unit jacktv")
    }

    /// Creates the admin with a one-time link and returns the cookie of its session.
    pub(crate) fn create_admin(&self, url: &str, curl_options: &str) -> String {
        let headers = self.run_ok(&format!(
            "set -e
             install -d -o jacktv /var/lib/jacktv/links
             touch /var/lib/jacktv/links/$(printf code | sha256sum | cut -d ' ' -f 1)
             curl -fsS {curl_options} -o /dev/null -D - -H 'Content-Type: application/json' \
                 -d '{{\"code\":\"code\",\"name\":\"{ADMIN_NAME}\",\"password\":\"{ADMIN_PASSWORD}\"}}' \
                 {url}/api/accounts"
        ));

        headers
            .lines()
            .find_map(|line| line.strip_prefix("set-cookie: ")?.split(';').next())
            .expect("the new account should have a session")
            .to_owned()
    }
}

// starts the program through `ld.so` like `run_program_as_unit`
fn install_command() -> String {
    format!("/usr/bin/ld.so {PROGRAM} install")
}

// builds the program because Cargo only builds the package of these tests by itself
fn build_program() {
    let status = Command::new(env::var("CARGO").expect("Cargo should run the tests"))
        .args(["build", "--locked", "--release", "--package", "server"])
        .status()
        .expect("Cargo should start");

    assert!(status.success(), "can't build jacktv");
}

impl Program<'_> {
    pub fn save_vpn_file(&self, content: &str) {
        self.request(&format!(
            "-T - {}/api/vpn/file <<'EOF'\n{content}\nEOF",
            self.url
        ));
    }

    pub fn start_apps(&self) {
        self.request(&format!("-X POST {}/api/apps/start", self.url));
    }

    pub fn vpn_status(&self) -> String {
        self.request(&format!("{}/api/vpn/status", self.url))
    }

    pub fn report(&self) -> String {
        self.request(&format!("{}/api/vpn/report", self.url))
    }

    // sends the cookie by hand because curl doesn't send `Secure` cookies to the `http://` address
    // of `start_program`
    fn request(&self, arguments: &str) -> String {
        self.environment.run_ok(&format!(
            "curl -fsS {} -H 'Cookie: {}' {arguments}",
            self.curl_options, self.cookie
        ))
    }
}
