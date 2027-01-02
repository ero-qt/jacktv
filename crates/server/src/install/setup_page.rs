use std::{
    fmt::Display,
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use tokio::{
    process::Command,
    time::{Instant, sleep},
};

use super::{
    Print,
    command::{run_ok, start_error},
    units::CADDY,
};
use crate::CONTENT_SECURITY_POLICY;

/// Time that Caddy has to get the certificate.
const LIMIT: Duration = Duration::from_secs(120);
const REQUEST_INTERVAL: Duration = Duration::from_secs(2);

pub(super) enum Answer {
    SetupPage,
    OtherProgram,
    /// The page doesn't answer or its certificate isn't valid. Has the error of `curl`.
    None(String),
}

pub(super) struct SetupPage {
    host: String,
    pub(super) url: String,
}

impl SetupPage {
    pub(super) fn new(host: impl Display) -> Self {
        Self {
            host: host.to_string(),
            url: format!("https://{host}"),
        }
    }

    /// Waits until the page answers with a valid certificate. Fails with the reason from Caddy's
    /// log after `LIMIT`. Fails at once if another program answers.
    pub(super) async fn wait(&self, caddy_start: SystemTime, print: Print<'_>) -> io::Result<()> {
        let start = Instant::now();
        let mut is_waiting = false;

        loop {
            let error = match self.request().await? {
                Answer::SetupPage => return Ok(()),
                Answer::OtherProgram => {
                    return Err(io::Error::other(format!(
                        "another program answers at {} instead of jacktv\n\n\
                         Stop the program that uses TCP port 443 and run 'sudo jacktv install' \
                         again.",
                        self.url
                    )));
                }
                Answer::None(error) => error,
            };
            if start.elapsed() > LIMIT {
                let caddy_error = self.read_caddy_error(caddy_start);
                let message = describe_failure(&self.url, caddy_error.as_deref(), &error);
                return Err(io::Error::other(message));
            }
            if !is_waiting {
                print(&format!("Waiting for {}", self.url));
                is_waiting = true;
            }
            sleep(REQUEST_INTERVAL).await;
        }
    }

    /// Requests the page and recognizes `jacktv` by its `Content-Security-Policy`.
    pub(super) async fn request(&self) -> io::Result<Answer> {
        let output = Command::new("curl")
            // ignores root's `.curlrc` because it can turn off the check of the certificate
            .arg("--disable")
            .args(["--silent", "--show-error", "--fail"])
            .args(["--max-time", "10", "--output", "/dev/null"])
            .args(["--write-out", "%header{content-security-policy}"])
            .args(["--noproxy", "*"])
            // connects to this server directly because some servers can't reach their own public
            // address behind NAT
            .args(["--connect-to", "::127.0.0.1:443"])
            .arg(&self.url)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|error| start_error("curl", &error))?;

        if output.status.success() {
            let policy = String::from_utf8_lossy(&output.stdout);
            return Ok(if policy.trim_end() == CONTENT_SECURITY_POLICY {
                Answer::SetupPage
            } else {
                Answer::OtherProgram
            });
        }
        let error = String::from_utf8_lossy(&output.stderr);
        Ok(Answer::None(
            error.lines().next().unwrap_or_default().to_owned(),
        ))
    }

    /// Returns `None` if the log can't be read or doesn't have an error.
    fn read_caddy_error(&self, caddy_start: SystemTime) -> Option<String> {
        let seconds = caddy_start
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let log = run_ok(
            "journalctl",
            &[
                "--unit",
                CADDY,
                "--since",
                &format!("@{seconds}"),
                "--output",
                "cat",
            ],
        );

        find_caddy_error(&log.ok()?, &self.host)
    }
}

fn describe_failure(url: &str, caddy_error: Option<&str>, curl_error: &str) -> String {
    let failure = match caddy_error {
        Some(error) => format!("{url} doesn't answer with a valid certificate\n\nCaddy: {error}"),
        None => format!("{url} doesn't answer\n\n{curl_error}"),
    };

    format!(
        "{failure}\n\n\
         TCP ports 80 and 443 have to be reachable from the internet. Run 'sudo jacktv install' \
         again after you've fixed it."
    )
}

/// Finds the last error in Caddy's log that is about the certificate of the host or that ended
/// Caddy. Returns `None` if Caddy got the certificate after the error.
fn find_caddy_error(log: &str, host: &str) -> Option<String> {
    for line in log.lines().rev() {
        if let Some(error) = line.strip_prefix("Error: ") {
            return Some(error.to_owned());
        }

        let entry: Value = serde_json::from_str(line).unwrap_or_default();
        if entry["identifier"] != host {
            continue;
        }
        if entry["msg"] == "certificate obtained successfully" {
            return None;
        }
        if let Some(error) = entry["error"].as_str() {
            return Some(error.to_owned());
        }
    }

    None
}

#[cfg(test)]
mod tests {
    mod caddy_error;
    mod failure;
}
