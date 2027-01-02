# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/2.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Made the time of a running step on the setup page count up without skipping tenths of a second.

### Fixed

- Fixed the name of the WireGuard file on the setup page, which changed to `wg0.conf` after a new login or a reload.

## [1.0.0-preview.1] - 2027-01-02

### Added

- Added Podman Quadlet units that run JackUI, Jackett and Postgres behind a WireGuard VPN.
- Added the `jacktv` program that serves the setup page, where a one-time link creates an account.
- Added `jacktv install`, which installs and starts all units and waits until the setup page has a valid certificate. If Caddy doesn't get a certificate, the command shows Caddy's reason.
- Added a one-time link for the first account, which `jacktv install` prints at the end.
- Added a question in `jacktv install` whether it should install missing packages like Podman with apt.
- Added the user `jacktv` and the settings files in `/var/lib/jacktv` with random passwords and keys. `jacktv install` creates both.
- Added `--public-ip` to `jacktv install`. Without it, the command uses the server's own public IPv4 address, or asks for the address if the server's own address is private.
- Added `--domain` to `jacktv install`. Without it, the command asks for an optional domain on the first run. It waits until the domain resolves to the server.
- Added updates with `jacktv install`. Another run keeps the settings, only restarts what has changed and removes the old images.
- Added `install.sh`, which downloads `jacktv` for x86-64 or ARM64, checks its checksum and runs `jacktv install`. The same command updates `jacktv`.
- Added `jacktv --version`.
- Added `jacktv licenses`, which prints the licenses of the packages in `jacktv`.
- Added a limit for JackUI's cache. `jacktv install` sets `JACKUI_STREAM_MAX_GB` in `/var/lib/jacktv/jackui.env` to half of the free disk space, but at least 10 GB and at most 50 GB. It keeps a value that is already there. Finished downloads don't count as part of the cache.
- Added memory limits for `jacktv` and the units of the containers.
- Added HTTPS for the setup page at the server's public IPv4 address. The unit `jacktv-caddy` gets the certificate from Let's Encrypt. The setup page can also be on a domain with its own certificate, and the IP address then redirects there.
- Added `jacktv.service`, which starts `jacktv` at boot.
- Added `/etc/jacktv/env`, which `jacktv` and `jacktv-caddy` read `JACKTV_PUBLIC_IP` from. `jacktv-caddy` also reads the optional `JACKTV_DOMAIN`.
- Added `/whoami` on port 80, which returns the address that a request came from.
- Added login and logout to the setup page. A session ends about 30 days after the last visit.
- Added a limit of 10 wrong logins per IP address within 15 minutes. The login form shows the time until the next try.
- Added a form for the VPN's WireGuard file to the setup page. Only admins can add the file.
- Added a VPN test to the setup page. After the file is saved, `jacktv` connects the VPN and checks that the VPN hides the server's address and that the kill switch blocks traffic without the tunnel. The page shows the current action, the result and the time of each step.
- Added the start of Jackett, Postgres and JackUI after the VPN has passed its test. The setup page shows the steps `Start Jackett` and `Start JackUI` and has a `Try again` button for a failed run.
- Added the cause of a failed step to the setup page, like the exit code of a unit, the HTTP status of a request or a time limit.
- Added a check of the VPN every 30 seconds after the setup has finished. `jacktv` stops the apps when the VPN stops working and starts them again after a passed VPN test, which it repeats by itself. The setup page shows `Apps stopped` and the time until the next try.
- Added restarts of apps that stop by themselves. `jacktv` looks at the apps every 30 seconds and starts an app again up to 3 times within 10 minutes.
- Added a report for a failed run, which an admin can copy from the setup page. It has the versions, the failed step, its cause and the last log lines of the unit. Passwords, keys, account names and IP addresses are replaced.
- Added log files in `/run/jacktv`, which each unit writes when it stops.
- Added `/var/lib/jacktv/jackett_api_key.txt`, which Jackett takes its API key from.
- Added a polkit rule that lets the user `jacktv` start and stop the units of the VPN and the apps.
- Added TV noise to the setup page while it logs in, creates an account, saves the VPN file, tests the VPN or starts the apps.
