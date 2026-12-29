# jacktv

jacktv helps you set up your own streaming service on your own server. Its Podman units run [JackUI](https://github.com/lgldsilva/jackui) and [Jackett](https://github.com/Jackett/Jackett) behind a WireGuard VPN.

- The apps only reach the internet and DNS servers through [Gluetun](https://github.com/qdm12/gluetun)'s tunnel.
- The apps can't reach other services on the server.
- Everything stops with the VPN container and stays off until you start the units again.

## Units

| Unit | Description |
|---|---|
| `jacktv-network` | Podman network for the pod |
| `jacktv-pod` | pod that all containers share |
| `jacktv-vpn` | Gluetun |
| `jacktv-postgres` | JackUI's database |
| `jacktv-jackett` | Jackett |
| `jacktv-jackui` | JackUI |

## Ports

| Port on `127.0.0.1` | Service |
|---|---|
| 8000 | Gluetun's control server |
| 8080 | setup page |
| 8888 | HTTP proxy into the tunnel |
| 8989 | JackUI |

## Systems

The units need Podman 5.4 or newer. They are tested on Debian 13 and Ubuntu 26.04 on x86-64. Install `catatonit` too if you install Podman with `--no-install-recommends`, because pods need it.

## Configure

```sh
sudo install -d -m 700 /var/lib/jacktv /var/lib/jacktv/wireguard
```

Put these variables in the `.env` files in `/var/lib/jacktv`:

| File | Variable | Value |
|---|---|---|
| `vpn.env` | `HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE` | `{"auth":"apikey","apikey":"<key>"}` |
| `postgres.env` | `POSTGRES_PASSWORD` | database password |
| `jackui.env` | `JACKUI_PG_PASSWORD` | same database password |
| `jackui.env` | `JACKUI_ADMIN_PASSWORD` | password for the `admin` user |
| `jackui.env` | `JACKUI_JWT_SECRET` | at least 32 random characters |
| `jackui.env` | `JACKETT_API_KEY` | Jackett's API key, see [First start](#first-start) |

> [!IMPORTANT]
> Without `HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE`, every program on the server can stop the VPN through port 8000.

Save the WireGuard config of your VPN provider as `/var/lib/jacktv/wireguard/wg0.conf`. `Endpoint` has to be an IP address.

## Install

```sh
sudo install -d /etc/containers/systemd
sudo install -m 644 deploy/* /etc/containers/systemd
sudo systemctl daemon-reload
# pulls the images first because systemd gives each unit 90 seconds to start
sed -n 's/^Image=//p' deploy/*.container | xargs -n 1 sudo podman pull
```

## First start

Jackett creates its API key on the first start. Start Jackett alone and copy the key to `JACKETT_API_KEY` in `jackui.env`:

```sh
sudo systemctl start jacktv-jackett
sudo podman exec jacktv-jackett grep APIKey /config/Jackett/ServerConfig.json
```

## Use

```sh
sudo systemctl start jacktv-jackett jacktv-jackui  # starts the VPN and the apps
sudo systemctl stop jacktv-vpn                     # stops the VPN and the apps
```

The units don't start at boot.

## Setup page

The owner of the server opens the setup page once after installing jacktv to see what the setup is waiting for. You need [Rust](https://rust-lang.org) and [Node.js](https://nodejs.org) 26 to build it.

```sh
npm --prefix web ci
npm --prefix web run build
cargo build --release  # puts the page into the program
target/release/jacktv
```

| Address | Answer |
|---|---|
| `http://127.0.0.1:8080/` | setup page |
| `http://127.0.0.1:8080/api/state` | stage as JSON, like `{"stage":"awaiting_owner"}` |

| Stage | Meaning |
|---|---|
| `awaiting_code` | `/var/lib/jacktv/setup-code.sha256` doesn't exist |
| `awaiting_owner` | `/var/lib/jacktv/setup-code.sha256` exists |

The user that runs `jacktv` needs access to `/var/lib/jacktv`. Without it, `/api/state` returns status 500.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- --deny warnings
npm --prefix web run check
npm --prefix web test
cargo test --locked --release --test service  # needs the built page
cargo test --locked --no-fail-fast  # also runs the units on both systems in containers
```

The container tests need the `podman` command, the `wireguard` kernel module and Podman's socket in `DOCKER_HOST`, like `unix:///run/user/1000/podman/podman.sock`. They run one at a time. Set `RUST_TEST_THREADS=4` to run 4 at once, each one needs about 1.2 GB of memory.

## License

[0BSD](license.md)
