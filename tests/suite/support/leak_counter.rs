use super::{Environment, WIREGUARD_PORT};

impl Environment {
    pub(super) fn start_leak_counter(&self) {
        self.run_ok(&format!(
            "nft --define vpn_server={} --define wireguard_port={WIREGUARD_PORT} \
             --file /etc/jacktv-test/leak-counter.nft",
            self.vpn_server.address
        ));
    }

    /// Returns how many packets left the containers next to the tunnel since the boot.
    pub(crate) fn leaked_packets(&self) -> u64 {
        let counter = self.run_ok("nft list counter inet leak leaked");

        counter
            .split_whitespace()
            .skip_while(|word| *word != "packets")
            .nth(1)
            .and_then(|count| count.parse().ok())
            .unwrap_or_else(|| panic!("no packet count in '{counter}'"))
    }
}
