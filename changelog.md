# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/2.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Added Podman Quadlet units that run JackUI, Jackett and Postgres behind a WireGuard VPN.
- Added the `jacktv` program that serves the setup page on `127.0.0.1:8080`, where a one-time link creates an account.
- Added login and logout to the setup page. A session ends about 30 days after the last visit.
- Added a form for the VPN's WireGuard file to the setup page. Only admins can add the file.
- Added a VPN test to the setup page. After the file is saved, `jacktv` connects the VPN and checks that the VPN hides the server's address and that the kill switch blocks traffic without the tunnel. The page shows the current action, the result and the time of each step.
- Added a polkit rule that lets the user `jacktv` start and stop the units of the VPN and the apps.
- Added TV noise to the setup page while it logs in, creates an account, saves the VPN file or tests the VPN.
