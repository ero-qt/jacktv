use std::{fs, sync::LazyLock, time::Duration};

use testcontainers::{Container, GenericImage, ImageExt, runners::SyncRunner};

use super::{
    Environment, Output, Program, build_image, program::PROGRAM_SOCKET, read_unit_values,
    repo_path, run_ok, vpn_server::start_forwarded_for_server, wait_until,
};

/// Public address of an environment, from a range for documentation (RFC 5737).
pub const PUBLIC_ADDRESS: &str = "198.51.100.1";
/// Domain that resolves to `PUBLIC_ADDRESS` after `Environment::add_domain_to_hosts`.
pub const DOMAIN: &str = "jacktv.example.com";

const PEBBLE_DIRECTORY: &str = "https://pebble:14000/dir";
const PEBBLE_ROOT: &str = "/etc/jacktv-test/pebble.minica.pem";
const ISSUING_ROOT: &str = "/etc/jacktv-test/issuing-root.pem";
const CADDYFILE_WITH_PEBBLE: &str = "/etc/jacktv-test/Caddyfile";

static PEBBLE_IMAGE: LazyLock<GenericImage> = LazyLock::new(|| build_image("pebble.Containerfile"));

/// Returns the `Caddyfile` with Pebble as the certificate authority.
///
/// Each environment uses it because Caddy would otherwise send requests to the real Let's Encrypt.
pub(crate) fn read_caddyfile_with_pebble() -> String {
    let caddyfile = fs::read_to_string(repo_path("deploy/Caddyfile")).unwrap();
    let options = caddyfile
        .strip_prefix("{\n")
        .expect("the Caddyfile should start with its global options");

    format!("{{\n\tacme_ca {PEBBLE_DIRECTORY}\n\tacme_ca_root {PEBBLE_ROOT}\n{options}")
}

impl Environment {
    /// Starts `jacktv` and Caddy with their units, waits for the certificate and creates the admin.
    pub fn start_public_page(&self) -> Program<'_> {
        let pebble = self.prepare_public_page(PUBLIC_ADDRESS);

        self.start_page(PUBLIC_ADDRESS, pebble)
    }

    /// Does the same as `start_public_page` with the page on `DOMAIN`.
    pub fn start_public_page_on_domain(&self) -> Program<'_> {
        let pebble = self.prepare_public_page(PUBLIC_ADDRESS);
        self.add_domain_to_hosts();
        self.add_to_env_file(&format!("JACKTV_DOMAIN={DOMAIN}"));

        self.start_page(DOMAIN, pebble)
    }

    fn start_page(&self, host: &str, pebble: Container<GenericImage>) -> Program<'_> {
        self.run_ok("systemctl enable --now jacktv && systemctl start jacktv-caddy");
        self.wait_for_program();
        self.wait_for_public_page();

        let url = format!("https://{host}");
        self.wait_for_url(&url);
        let curl_options = format!("--cacert {ISSUING_ROOT}");
        let cookie = self.create_admin(&url, &curl_options);

        Program {
            environment: self,
            url,
            curl_options,
            cookie,
            _whoami_server_or_pebble: pebble,
        }
    }

    /// Installs `jacktv.service`, writes `JACKTV_PUBLIC_IP` to `/etc/jacktv/env` and starts Pebble.
    pub fn prepare_public_page(&self, public_ip: &str) -> Container<GenericImage> {
        self.assert_caddyfile_has_pebble();
        self.publish_address();
        self.route_exit_address();
        let pebble = self.start_pebble();
        self.add_pebble_to_caddy(&pebble);
        self.save_issuing_root();

        self.run_ok(&format!(
            "set -e
             install -m 644 /etc/containers/systemd/jacktv.service /etc/systemd/system
             mkdir /etc/jacktv
             echo 'JACKTV_PUBLIC_IP={public_ip}' > /etc/jacktv/env
             systemctl daemon-reload"
        ));

        pebble
    }

    /// Starts Pebble and adds its certificate authority to the system's certificate store, so
    /// `jacktv install` can get a certificate for `PUBLIC_ADDRESS`.
    pub fn prepare_install(&self) -> Container<GenericImage> {
        self.publish_address();
        self.route_exit_address();
        let pebble = self.start_pebble();
        self.add_pebble_to_caddy(&pebble);
        self.save_issuing_root();
        self.run_ok(&format!(
            "cp {ISSUING_ROOT} /usr/local/share/ca-certificates/pebble.crt
             update-ca-certificates"
        ));

        pebble
    }

    /// Replaces the `Caddyfile` in Caddy's container and blocks the names of Let's Encrypt because
    /// `jacktv install` writes the `Caddyfile` that uses the real Let's Encrypt.
    pub(crate) fn keep_caddy_from_lets_encrypt(&self) {
        let caddyfile = read_caddyfile_with_pebble();
        let volumes: String = read_unit_values("jacktv-caddy.container", "Volume=")
            .iter()
            .map(|volume| volume.replace("./Caddyfile:", &format!("{CADDYFILE_WITH_PEBBLE}:")))
            .map(|volume| format!("Volume={volume}\n"))
            .collect();

        // the empty `Volume=` removes the volumes of the unit
        self.run_ok(&format!(
            "set -e
             for name in acme-v02 acme-staging-v02; do
                 echo \"127.0.0.1 $name.api.letsencrypt.org\" >> /etc/hosts
             done
             cat > {CADDYFILE_WITH_PEBBLE} <<'EOF'\n{caddyfile}\nEOF
             mkdir -p /etc/containers/systemd/jacktv-caddy.container.d
             cat > /etc/containers/systemd/jacktv-caddy.container.d/caddyfile.conf <<'EOF'
[Container]
Volume=
{volumes}EOF
             systemctl daemon-reload"
        ));

        let unit = self.run_ok("systemctl cat jacktv-caddy");
        let command = unit
            .lines()
            .find(|line| line.starts_with("ExecStart="))
            .expect("Caddy's unit should have a command");
        assert!(
            command.contains(&format!("{CADDYFILE_WITH_PEBBLE}:"))
                && command.matches("Caddyfile").count() == 2,
            "Caddy would use the real Let's Encrypt: {command}"
        );
    }

    /// Checks that Caddy only got its certificates from Pebble.
    pub fn assert_caddy_only_used_pebble(&self) {
        let log = self.run_ok("journalctl --no-pager --unit jacktv-caddy");

        assert!(log.contains(PEBBLE_DIRECTORY), "{log}");
        assert!(!log.contains("letsencrypt.org"), "{log}");
        self.run_ok(
            "for name in acme-v02 acme-staging-v02; do
                 podman exec jacktv-caddy cat /etc/hosts \
                     | grep -q \"^127.0.0.1.*$name.api.letsencrypt.org\" || exit 1
             done",
        );
    }

    /// Lets the environment and Pebble look up `DOMAIN`.
    pub fn add_domain_to_hosts(&self) {
        let add_domain = format!("echo '{PUBLIC_ADDRESS} {DOMAIN}' >> /etc/hosts");

        self.run_ok(&add_domain);
        // adds the domain for Pebble because its container shares `/etc/hosts` with the VPN server
        run_ok(&self.vpn_server.container, &add_domain);
    }

    pub fn add_to_env_file(&self, line: &str) {
        self.run_ok(&format!("echo '{line}' >> /etc/jacktv/env"));
    }

    // runs before `/etc/jacktv/env` exists because Caddy can't start without the file
    fn assert_caddyfile_has_pebble(&self) {
        let caddyfile = self.run_ok("cat /etc/containers/systemd/Caddyfile");

        assert!(
            caddyfile.contains(&format!("\n\tacme_ca {PEBBLE_DIRECTORY}\n")),
            "Caddy would use the real Let's Encrypt: {caddyfile}"
        );
    }

    /// Lets the VPN server and the environment reach the environment at `PUBLIC_ADDRESS`.
    fn publish_address(&self) {
        let address = self.address();

        run_ok(
            &self.vpn_server.container,
            &format!("ip route replace {PUBLIC_ADDRESS} via {address}"),
        );
        self.run_ok(&format!(
            "nft --define public={PUBLIC_ADDRESS} --define private={address} \
             --file /etc/jacktv-test/public-address.nft"
        ));
    }

    fn start_pebble(&self) -> Container<GenericImage> {
        // shares the network of the VPN server because the VPN server has the route to the public
        // address
        PEBBLE_IMAGE
            .clone()
            .with_network(format!("container:{}", self.vpn_server.container.id()))
            .start()
            .expect("Pebble should start")
    }

    /// Adds Pebble's address and root certificate to the environment and to Caddy's container.
    fn add_pebble_to_caddy(&self, pebble: &Container<GenericImage>) {
        let root = pebble
            .copy_file_from("/test/certs/pebble.minica.pem", Vec::new())
            .expect("Pebble should have its root certificate");
        let root = String::from_utf8(root).unwrap();

        self.run_ok(&format!(
            "set -e
             echo '{root}' > {PEBBLE_ROOT}
             echo '{address} pebble' >> /etc/hosts
             mkdir -p /etc/containers/systemd/jacktv-caddy.container.d
             printf '[Container]\nVolume={PEBBLE_ROOT}:{PEBBLE_ROOT}:ro\n' \
                 > /etc/containers/systemd/jacktv-caddy.container.d/pebble.conf",
            address = self.vpn_server.address
        ));
    }

    /// Waits for Pebble and saves the root certificate of the certificates that it issues.
    fn save_issuing_root(&self) {
        wait_until("Pebble answers", Duration::from_secs(30), || {
            self.run(&format!(
                "curl -fsS --cacert {PEBBLE_ROOT} -o {ISSUING_ROOT} https://pebble:15000/roots/0"
            ))
            .status
                == 0
        });
    }

    pub fn wait_for_public_page(&self) {
        self.wait_for_url(&format!("https://{PUBLIC_ADDRESS}"));
    }

    fn wait_for_url(&self, url: &str) {
        wait_until(&format!("{url} answers"), Duration::from_secs(60), || {
            self.request_public(&format!("-f {url}")).status == 0
        });
    }

    /// Runs `curl` and only trusts the certificate authority of the test.
    pub fn request_public(&self, arguments: &str) -> Output {
        self.run(&format!(
            "curl -sS --max-time 10 --cacert {ISSUING_ROOT} {arguments}"
        ))
    }

    /// Runs `openssl s_client` for the public page.
    pub fn connect_public(&self, options: &str) -> Output {
        self.run(&format!(
            "timeout 10 openssl s_client -connect {PUBLIC_ADDRESS}:443 -CAfile {ISSUING_ROOT} \
             {options} < /dev/null 2>&1"
        ))
    }

    /// Replaces `jacktv` with a server that returns the `X-Forwarded-For` headers of each request.
    pub fn replace_program_with_forwarded_for_server(&self) -> Container<GenericImage> {
        self.run_ok("systemctl stop jacktv");
        let server = start_forwarded_for_server(self.container.id());
        // connects the socket of `jacktv` to the port because the server runs in another container
        self.run_ok(&format!(
            "systemd-run --unit forwarded-for --socket-property ListenStream={PROGRAM_SOCKET} \
             /usr/lib/systemd/systemd-socket-proxyd 127.0.0.1:8080"
        ));
        self.wait_for_program();

        server
    }

    pub fn reboot(&self) {
        self.container.stop().expect("the environment should stop");
        self.container
            .start()
            .expect("the environment should start again");
        self.occupy_root_cgroup();
        self.wait_for_systemd();
        // sets the routes and the NAT rules again because the container has a new network
        self.publish_address();
        self.route_exit_address();
    }
}
