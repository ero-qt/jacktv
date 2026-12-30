use std::{env, process::Command, time::Duration};

use testcontainers::{Container, CopyTargetOptions, GenericImage, ImageExt};

use super::{
    Environment, repo_path,
    vpn_server::{EXIT_ADDRESS, start_whoami_server},
    wait_until,
};

const PROGRAM: &str = "/usr/local/bin/jacktv";
const URL: &str = "http://127.0.0.1:8080";

/// The running `jacktv` program and the session of its admin.
pub struct Program<'a> {
    environment: &'a Environment,
    cookie: String,
    _whoami_server: Container<GenericImage>,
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

    /// Starts `jacktv` as its own user and creates the admin.
    pub fn start_program(&self) -> Program<'_> {
        let whoami_server = start_whoami_server(self.container.id());
        self.run_ok(&format!(
            "ip route add {EXIT_ADDRESS} via {}",
            self.vpn_server.address
        ));

        // starts the program through `ld.so` because a build from NixOS has another loader path
        self.run_ok(&format!(
            "systemd-run --unit jacktv --uid jacktv --setenv JACKTV_PUBLIC_IP={} \
             /usr/bin/ld.so {PROGRAM}",
            self.address()
        ));
        wait_until("jacktv answers", Duration::from_secs(30), || {
            self.run(&format!("curl -fsS -o /dev/null {URL}")).status == 0
        });

        Program {
            environment: self,
            cookie: self.create_admin(),
            _whoami_server: whoami_server,
        }
    }

    pub fn program_log(&self) -> String {
        self.run_ok("journalctl --no-pager --unit jacktv")
    }

    fn create_admin(&self) -> String {
        let headers = self.run_ok(&format!(
            "set -e
             install -d -o jacktv /var/lib/jacktv/links
             touch /var/lib/jacktv/links/$(printf code | sha256sum | cut -d ' ' -f 1)
             curl -fsS -o /dev/null -D - -H 'Content-Type: application/json' \
                 -d '{{\"code\":\"code\",\"name\":\"ada\",\"password\":\"long enough password\"}}' \
                 {URL}/api/accounts"
        ));

        headers
            .lines()
            .find_map(|line| line.strip_prefix("set-cookie: ")?.split(';').next())
            .expect("the new account should have a session")
            .to_owned()
    }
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
        self.request(&format!("-T - {URL}/api/vpn/file <<'EOF'\n{content}\nEOF"));
    }

    pub fn start_apps(&self) {
        self.request(&format!("-X POST {URL}/api/apps/start"));
    }

    pub fn vpn_status(&self) -> String {
        self.request(&format!("{URL}/api/vpn/status"))
    }

    pub fn report(&self) -> String {
        self.request(&format!("{URL}/api/vpn/report"))
    }

    // sends the cookie by hand because curl doesn't send `Secure` cookies to an `http://` address
    fn request(&self, arguments: &str) -> String {
        self.environment.run_ok(&format!(
            "curl -fsS -H 'Cookie: {}' {arguments}",
            self.cookie
        ))
    }
}
