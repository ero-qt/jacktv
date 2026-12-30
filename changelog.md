# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/2.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Added Podman Quadlet units that run JackUI, Jackett and Postgres behind a WireGuard VPN.
- Added the `jacktv` program that serves the setup page on `127.0.0.1:8080`, where a one-time link creates an account.
- Added login and logout to the setup page. A session ends about 30 days after the last visit.
- Added a form for the VPN's WireGuard file to the setup page. Only admins can add the file.
- Added TV noise to the setup page while it logs in, creates an account or saves the VPN file.
