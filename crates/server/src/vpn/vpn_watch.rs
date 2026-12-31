use std::{net::Ipv4Addr, time::Duration};

use tokio::time::{Instant, sleep_until};

use super::{gluetun::read_whoami, vpn_status::Failure, vpn_test::check_address};
use crate::{System, setup::Worker};

/// Time from the start of a check to the start of the next check.
const CHECK_INTERVAL: Duration = Duration::from_secs(30);
/// The apps stop after this many checks in a row without a valid answer.
const MAX_FAILED_CHECKS: usize = 3;

impl<S: System> Worker<S> {
    /// Checks the VPN of a finished run until the VPN stops working. The step `check_address` then
    /// runs again.
    pub(crate) async fn watch_vpn(&self, run: u64) -> Failure {
        let Some(public_ip) = self.settings.public_ip else {
            return Failure::NoPublicIp;
        };

        let mut check_start = Instant::now();
        let mut failed_checks = 0;
        let failure = loop {
            sleep_until(check_start + CHECK_INTERVAL).await;
            check_start = Instant::now();

            match self.check_vpn(public_ip).await {
                Ok(()) => failed_checks = 0,
                Err(failure @ Failure::NoConnection { .. }) => {
                    failed_checks += 1;
                    if failed_checks == MAX_FAILED_CHECKS {
                        break failure;
                    }
                }
                Err(failure) => break failure,
            }
        };

        self.update(run, |status| status.return_to_address_check(check_start));
        failure
    }

    async fn check_vpn(&self, public_ip: Ipv4Addr) -> Result<(), Failure> {
        let address = self
            .wait_for_vpn(read_whoami(self.settings.gluetun_proxy, public_ip))
            .await?;

        check_address(address, public_ip)
    }
}
