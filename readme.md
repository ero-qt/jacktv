# jacktv

jacktv helps you set up your own streaming service on your own server. Its Podman units run [JackUI](https://github.com/lgldsilva/jackui) and [Jackett](https://github.com/Jackett/Jackett) behind a WireGuard VPN.

- The apps only reach the internet and DNS servers through [Gluetun](https://github.com/qdm12/gluetun)'s tunnel.
- The apps can't reach other services on the server.
- Everything stops with the VPN container and stays off until you or `jacktv` start the units again.
- `jacktv` stops the apps when the [VPN stops working](#vpn-and-app-checks) and starts them again after a passed test.
- `jacktv` starts an app again after it [crashes](#vpn-and-app-checks).

## Units

| Unit | Description |
|---|---|
| `jacktv-network` | Podman network for the pod |
| `jacktv-pod` | pod that all containers share |
| `jacktv-vpn` | Gluetun |
| `jacktv-postgres` | JackUI's database |
| `jacktv-jackett` | Jackett |
| `jacktv-jackui` | JackUI |
| `jacktv-caddy` | [Caddy](https://github.com/caddyserver/caddy), serves the setup page over HTTPS |
| `jacktv` | program behind the setup page |

## Ports

Caddy listens on all IPv4 addresses of the server:

| Port | Service |
|---|---|
| TCP 80 | `/whoami` for the [VPN test](#vpn-test), redirect to HTTPS for all other addresses |
| TCP 443 | setup page, or redirect to your [domain](#domain) for the IP address |
| UDP 443 | setup page over HTTP/3 |

TCP ports 80 and 443 have to be reachable from the internet. The other services only listen on `127.0.0.1`:

| Port on `127.0.0.1` | Service |
|---|---|
| 8000 | Gluetun's control server |
| 8888 | HTTP proxy into the tunnel |
| 8989 | JackUI |

`jacktv` doesn't use a port. It listens on the Unix socket `/run/jacktv-socket/jacktv.sock`, which only root, the user `jacktv` and Caddy can connect to. `jacktv` replaces the socket each time it starts, so Caddy's requests go to the `jacktv` that started last.

## Systems

The units need systemd and Podman 5.4 or newer. They are tested on Debian 13 and Ubuntu 26.04, on x86-64 and ARM64.

| Server | RAM | CPU cores |
|---|---|---|
| smallest | 2 GB | 2 |
| recommended | 4 GB | 4 |

These sizes are estimates. JackUI needs most of the memory when it converts a video, especially in 4K.

[`jacktv install`](#install) offers to install these packages with apt if they're missing:

| Package | Used for |
|---|---|
| `podman` | containers |
| `catatonit` | Podman's pods |
| `nftables` | Podman's networks |
| `polkitd` | permission for `jacktv` to start and stop the VPN and the apps |
| `curl`, `ca-certificates` | check of the setup page's certificate |

## Install

```sh
curl -fsSL https://github.com/ero-qt/jacktv/releases/latest/download/install.sh | sudo sh
```

The script downloads `jacktv`, checks its SHA-256 checksum and saves it as `/usr/local/bin/jacktv`. Then it runs `jacktv install`, which installs and starts the units and prints a one-time link to the [setup page](#setup-page):

```text
Open this link to create your account:

https://jacktv.example.com/#<code>
```

1. `jacktv install` asks whether it should install missing [packages](#systems).
2. It finds the server's [public address](#public-address) and asks for your [domain](#domain).
3. It creates the user `jacktv` and the [settings](#settings).
4. It pulls the images, sets the size of [JackUI's cache](#cache-and-memory) and writes the [units](#change-the-units).
5. It starts `jacktv-caddy` and `jacktv` and lets them start at boot.
6. It waits up to 2 minutes until the setup page answers with a valid [certificate](#certificate). If it doesn't, the command shows Caddy's reason and returns exit code 1.

If you answer no or there is no terminal, it shows the command that installs the packages and returns exit code 1. Ctrl+C stops the download of the packages, but an installation that has started finishes first. If apt only has a Podman version older than 5.4, it doesn't install anything.

The link only appears in a terminal. Another run creates a new link and the old one stops working. After you've created the account, the command shows the address of the setup page instead.

### Options

| Option | Value |
|---|---|
| `--domain` | [domain](#domain) for the setup page |
| `--public-ip` | server's [public IPv4 address](#public-address) |

Put the options after `sh -s --`:

```sh
curl -fsSL https://github.com/ero-qt/jacktv/releases/latest/download/install.sh | sudo sh -s -- --domain jacktv.example.com
```

You can also use them with `sudo jacktv install` when `jacktv` is already installed.

### Read the script first

```sh
curl -fsSLO https://github.com/ero-qt/jacktv/releases/latest/download/install.sh
less install.sh
sudo sh install.sh
```

### Install a pre-release

The install command uses the latest normal release. For a [pre-release](https://github.com/ero-qt/jacktv/releases), use its own URL `https://github.com/ero-qt/jacktv/releases/download/<version>/install.sh`. The normal install command can replace a pre-release with an older version.

### Update

Run the [install command](#install) again. It replaces `jacktv` if there is a newer release, keeps your settings, pulls new images and replaces changed units:

| Changed | Restarts |
|---|---|
| `jacktv-caddy`, `Caddyfile`, address or domain | `jacktv-caddy` |
| `jacktv`, its unit or the address | `jacktv`, and then the VPN and the apps because of the [VPN test](#vpn-test) |
| units of the VPN or the apps, or `jackui.env` | `jacktv`, the VPN and the apps |

After the setup page answers, it removes the old images of the replaced units, except images that a [drop-in](#change-the-units) or another container still uses.

Everything else keeps running. `jacktv-caddy` also restarts if the setup page doesn't answer. If the command fails or you press Ctrl+C, run it again to finish. Only 1 `jacktv install` can run at a time.

### Change the units

| Folder | Files |
|---|---|
| `/etc/containers/systemd` | units of the containers, network and pod, `Caddyfile`, `jacktv-vpn-rules.txt` |
| `/etc/systemd/system` | `jacktv.service` |
| `/etc/polkit-1/rules.d` | `50-jacktv.rules`, lets the user `jacktv` start and stop `jacktv-vpn`, `jacktv-postgres`, `jacktv-jackett` and `jacktv-jackui` without root |
| `/etc/tmpfiles.d` | `50-jacktv.conf`, creates the folders for the [log files](#log-files) and [`jacktv`'s socket](#ports) |

`jacktv install` replaces changes in these files. Put your own settings in a drop-in, which it doesn't touch, like `/etc/containers/systemd/jacktv-jackui.container.d/timezone.conf`:

```ini
[Container]
Environment=TZ=Europe/Berlin
```

```sh
sudo systemctl daemon-reload
sudo systemctl restart jacktv  # restarts the VPN and the apps too, use jacktv-caddy for Caddy's drop-ins
```

### Public address

`jacktv install` saves the server's public IPv4 address as `JACKTV_PUBLIC_IP` and your [domain](#domain) as `JACKTV_DOMAIN` in `/etc/jacktv/env`. It keeps a saved address. If no address is saved, it uses the server's own address if it's public. It asks for the address in these cases:

- no address is saved and the server only has a private address because it's behind NAT,
- the server has a new public address and the saved address doesn't belong to the server.

The public address is in your provider's control panel, or in your router at home.

Use `--public-ip` to set or change the address without a question:

```sh
sudo jacktv install --public-ip 203.0.113.5
```

### Settings

The folder `/var/lib/jacktv` has random passwords and keys and the size of JackUI's cache. Only root and `jacktv` can open it. Another run only adds what's missing.

| File in `/var/lib/jacktv` | Variable | Value |
|---|---|---|
| `vpn.env` | `HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE` | `{"auth":"apikey","apikey":"<key>"}` |
| `postgres.env` | `POSTGRES_PASSWORD` | database password |
| `jackui.env` | `JACKUI_PG_PASSWORD` | same database password |
| `jackui.env` | `JACKUI_ADMIN_PASSWORD` | password for the `admin` user |
| `jackui.env` | `JACKUI_JWT_SECRET` | at least 32 random characters |
| `jackui.env` | `JACKETT_API_KEY` | same key as in [`jackett_api_key.txt`](#jacketts-api-key) |
| `jackui.env` | `JACKUI_STREAM_MAX_GB` | size of [JackUI's cache](#cache-and-memory) in GB |

You can add your own variables to the files. If the database password or Jackett's key is different in 2 files, `sudo jacktv install` copies the value from `jackui.env` to the other file. It keeps the old database password as a comment in `postgres.env` because a database that already exists still uses the password from its first start.

> [!IMPORTANT]
> Without `HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE`, every program on the server can stop the VPN through port 8000.

Add the WireGuard config of your VPN provider as an admin on the [setup page](#setup-page) or save it as `wg0.conf`:

```sh
sudo install -o jacktv -g jacktv -m 600 wg0.conf /var/lib/jacktv/wireguard
```

Gluetun uses `gluetun.conf` instead of `wg0.conf` if both exist in the folder. `jacktv` writes `gluetun.conf` for each [VPN test](#vpn-test), so restart `jacktv` after you change `wg0.conf` yourself. `Endpoint` only has to be an IP address if you start the units without `jacktv` and `gluetun.conf` doesn't exist.

### Cache and memory

JackUI keeps streamed videos in its cache. `jacktv install` limits the cache to half of the free disk space, but at least 10 GB and at most 50 GB. Space that the cache uses already counts as free. Change `JACKUI_STREAM_MAX_GB` in `/var/lib/jacktv/jackui.env` to use another size and restart `jacktv`:

```sh
sudo systemctl restart jacktv  # restarts the VPN and the apps too
```

- The size has to be a whole number from 1 on. JackUI doesn't limit the cache for any other value.
- The cache can get larger than the limit because JackUI doesn't remove videos that are in use.
- Finished downloads are in `/data/downloads` in the volume `jacktv-jackui` and don't count as part of the cache.
- JackUI's second cache for files from slow network drives is off.

These units have a memory limit:

| Unit | `MemoryMax` |
|---|---|
| `jacktv-jackui` | `60%` of the server's RAM |
| `jacktv-vpn`, `jacktv-jackett` | `512M` |
| `jacktv-postgres`, `jacktv-caddy`, `jacktv` | `256M` |

Use a [drop-in](#change-the-units) to change a limit, like `/etc/containers/systemd/jacktv-jackui.container.d/memory.conf`:

```ini
[Service]
MemoryMax=70%
```

The folder for `jacktv`'s drop-ins is `/etc/systemd/system/jacktv.service.d`. A login needs 64 MiB for its password hash, so leave enough memory for it.

### Domain

The setup page opens at `https://203.0.113.5`, or at your domain if you have one. `jacktv install` asks for the domain in a terminal if no valid address is saved yet:

```text
Domain (optional): example.com
Subdomain [jacktv]:
Address: https://jacktv.example.com
```

Press Enter at `Domain` to use the IP address. Enter `@` at `Subdomain` to use `example.com` itself. Use `--domain` with the full name to set or change the domain without a question:

```sh
sudo jacktv install --domain jacktv.example.com
```

The domain has to resolve to the server's public address. If it doesn't, `jacktv install` shows the DNS record and waits for it before it changes anything:

```text
Add this DNS record:

  Type   Name     Value
  A      jacktv   203.0.113.5

Waiting for jacktv.example.com to resolve to 203.0.113.5
```

- A new record can take a while to show up because DNS servers remember for some time that a name didn't exist. You can press Ctrl+C and run the command again later.
- Remove AAAA records of the domain because Caddy only listens on IPv4.
- Turn off your DNS provider's proxy for the domain, like Cloudflare's, because the domain resolves to the proxy's address otherwise.
- Without a terminal, `jacktv install` doesn't wait. It returns exit code 1 if the domain doesn't resolve to the server.
- Enter a name with non-ASCII characters in its `xn--` form.

Remove the line with `JACKTV_DOMAIN` from `/etc/jacktv/env` and run `sudo jacktv install` to use the IP address again.

### Jackett's API key

- `jackett_api_key.txt` has to end without a line break because Jackett would use the line break as part of the key.
- The file has mode 644 because Jackett reads it as another user. Other users on the server can't read it because `/var/lib/jacktv` has mode 700.
- Jackett only uses the file while its own config doesn't have a key. For a `jacktv-jackett` volume with another key, remove the volume, which also removes Jackett's indexers and settings:

```sh
sudo systemctl stop jacktv-vpn
sudo podman volume rm jacktv-jackett
```

## Use

`jacktv` starts the apps after it has tested the VPN, see [Setup page](#setup-page).

```sh
sudo systemctl stop jacktv-vpn                     # stops the VPN and the apps
sudo systemctl start jacktv-jackett jacktv-jackui  # starts the VPN and the apps without the VPN test
```

Only `jacktv` and `jacktv-caddy` start at boot. `jacktv` then tests the VPN and starts the apps. The setup page stays reachable while the VPN is off.

`jacktv` [checks the VPN and the apps](#vpn-and-app-checks) every 30 seconds and also starts them again after you stop them. Stop `jacktv` first if you want them to stay off:

```sh
sudo systemctl stop jacktv jacktv-vpn
```

## Setup page

You create an account on the setup page with the one-time link from [`sudo jacktv install`](#install) and log in there with its name and password. The first account is an admin and can add the VPN's WireGuard file there.

Anyone who has the link can create the account, so keep it secret until you've used it. Creating the account also logs you in.

Open `https://203.0.113.5` or your domain without a code to log in again. Names are case-sensitive. A session ends when you log out or about 30 days after your last visit.

After 10 wrong logins from the same IP address within 15 minutes, `jacktv` blocks all logins from this address until the oldest of the 10 is 15 minutes old. People behind the same address share the limit. Restarting `jacktv` resets it.

| File in `/var/lib/jacktv` | Content |
|---|---|
| `links/<SHA-256 of the code>` | empty, makes the link valid until it's used |
| `accounts.json` | names, admin rights, random IDs, Argon2id password hashes and the hash of each account's link |
| `sessions.json` | SHA-256 of each session's token, the ID of the session's account and the time of the last visit |
| `wireguard/wg0.conf` | WireGuard file with your private key, unchanged |
| `wireguard/gluetun.conf` | copy of `wg0.conf` for Gluetun, with the address of the VPN server if `Endpoint` has a name |
| `vpn_file.json` | name of the file that an admin uploaded on the setup page and the SHA-256 of its content |
| `setup_finished` | empty, exists after a run with the current WireGuard file has finished |

| Address | Body | Status |
|---|---|---|
| `GET /` | | 200 with the setup page |
| `POST /api/links/check` | `code` | 204 for a valid link or 404 for an invalid link |
| `POST /api/accounts` | `code`, `name`, `password` | 201 with a session cookie, 404 for an invalid link, 409 for a taken name or 422 for a missing name or a password under 12 characters, with `name`, `password` or both in `wrong` |
| `POST /api/login` | `name`, `password` | 204 with a session cookie, 401 after 1 second for a wrong name or password or 429 with the seconds until the next try in `Retry-After` |
| `POST /api/logout` | | 204, also without a session |
| `GET /api/me` | | 200 with `name` and `admin` of the logged-in account or 401 without a session |
| `PUT /api/vpn/file?name=<file name>` | WireGuard file | 204 for a saved file, 401 without a session, 403 for an account that isn't an admin, 413 for too large a file or 422 with the missing keys in `missing` |
| `GET /api/vpn/status` | | 200 with the [status](#vpn-test) of the VPN test and the apps, 404 before the first test, 401 without a session or 403 for an account that isn't an admin |
| `GET /api/vpn/report` | | 200 with the [report](#report) of a failed run as plain text, 404 if the latest run hasn't failed, 401 without a session or 403 for an account that isn't an admin |
| `POST /api/apps/start` | | 204 for a new run from the [VPN test](#vpn-test) on, 404 before the first test, 401 without a session or 403 for an account that isn't an admin |

`name` in `PUT /api/vpn/file` is optional and percent-encoded. `jacktv` saves the file without a name if the name is blank, is longer than 255 bytes or has control characters or characters that change the text direction.

The `POST` bodies are JSON. If a value in the body is missing or isn't text, the address returns status 422 without a body. The `/api` addresses return status 500 when `jacktv` can't read or write its files.

### Certificate

Caddy gets a certificate for `JACKTV_PUBLIC_IP` from [Let's Encrypt](https://letsencrypt.org). It's valid for about 6 days. Caddy [renews it automatically](https://caddyserver.com/docs/automatic-https). Let's Encrypt has to reach the server on port 80 or 443 each time.

Caddy also gets a certificate for the domain if `JACKTV_DOMAIN` is set. The IP address keeps its certificate, so `https://<JACKTV_PUBLIC_IP>` redirects to the domain without a browser warning.

- `jacktv-caddy` doesn't start if `JACKTV_PUBLIC_IP` isn't an IPv4 address or `JACKTV_DOMAIN` isn't a domain in lowercase.
- `jacktv-caddy` tries to start again every 5 seconds after an error, for example while another program uses port 80.
- `jacktv install` returns an error if another program uses port 443 and answers instead of `jacktv`.
- Browsers can't open the setup page if `JACKTV_PUBLIC_IP` is another server's address or `JACKTV_DOMAIN` resolves to one because Caddy doesn't get a certificate then.
- The certificates are in the volume `jacktv-caddy`.

```sh
journalctl --unit jacktv-caddy  # shows why Caddy didn't get a certificate
```

### VPN test

`jacktv` tests the VPN each time an admin saves a WireGuard file. It also tests the VPN when it starts if there is a file already. The test stops and starts `jacktv-vpn`, which stops the apps too. The apps only start again after the VPN has passed the test.

1. Start Gluetun: `jacktv` looks up the VPN server if `Endpoint` has a name, then it stops and starts `jacktv-vpn` and the VPN connects.
2. Check address: `http://<JACKTV_PUBLIC_IP>/whoami` returns a public address through the VPN that isn't `JACKTV_PUBLIC_IP`.
3. Check kill switch: the same request fails while the tunnel is stopped and works again after the tunnel starts.
4. Start Jackett: `jacktv` starts `jacktv-jackett` and waits until Jackett answers.
5. Start JackUI: `jacktv` starts `jacktv-postgres` and `jacktv-jackui`. JackUI has 120 seconds to return status 200 for `http://127.0.0.1:8989/healthz`.

The setup page shows the current action, the result and the time of each step.

`jacktv` starts the apps with `systemctl start --job-mode=ignore-requirements`, so an app doesn't start if `jacktv-vpn` has stopped since the test. Without this option, systemd would start `jacktv-vpn` again without a test.

`/whoami` has to return the IPv4 address that a request came from, as plain text without a line break. Caddy serves it on port 80. If one of the first 3 steps fails, `jacktv` stops `jacktv-vpn` and shows the cause on the setup page. If an app doesn't start, `jacktv` stops the apps but not `jacktv-vpn`. `Try again` on the setup page repeats all steps after any failed run.

`GET /api/vpn/status` returns this JSON:

| Name | Value |
|---|---|
| `status` | `running`, `finished` or `failed`, a failed run is `running` until `jacktv-vpn` or the apps have stopped |
| `reason` | why the run failed, only for `failed` |
| `cause` | what went wrong, only for the reasons `no_connection`, `internal` and `app_not_started` |
| `next_try_seconds` | seconds until `jacktv` [runs all steps again](#vpn-and-app-checks), rounded up, or `null` if it doesn't, only for `failed` |
| `finished_before` | whether a run with the current WireGuard file has finished before |
| `file_name` | name of the uploaded WireGuard file, or `null` if `jacktv` doesn't know it or `wg0.conf` was changed by hand |
| `server` | name or address of the VPN server |
| `public_ip` | `JACKTV_PUBLIC_IP` |
| `vpn_address` | address that `/whoami` returned through the VPN |
| `steps` | `start_gluetun`, `check_address`, `check_kill_switch`, `start_jackett` and `start_jackui` in this order |

`server`, `public_ip` and `vpn_address` are `null` until the run gets to them. Each step has these values:

| Name | Value |
|---|---|
| `name` | name of the step |
| `state` | `waiting`, `running`, `done` or `failed` |
| `action` | current or failed action: `look_up_server`, `stop_unit`, `start_unit`, `request_through_vpn`, `stop_tunnel`, `request_without_tunnel`, `start_tunnel`, `start_jackett`, `start_postgres`, `start_jackui`, `request_health` or `null` |
| `milliseconds` | time that the step has taken |

`POST /api/apps/start` repeats any failed run. A failed run has one of these reasons:

| `reason` | Description |
|---|---|
| `no_connection` | the VPN or its tunnel didn't start or stop, or `/whoami` didn't return an address |
| `address_not_hidden` | `/whoami` returned `JACKTV_PUBLIC_IP` or an address that isn't public |
| `kill_switch_failed` | the request to `/whoami` got through while the tunnel was stopped |
| `server_not_found` | `jacktv` didn't find an IPv4 address for the name in `server` |
| `no_public_ip` | `JACKTV_PUBLIC_IP` isn't an IPv4 address |
| `internal` | `jacktv` couldn't read or write its files or find the API key in `vpn.env` |
| `app_not_started` | an app didn't start or [ended too often](#vpn-and-app-checks) |

`cause` has a `type` and these values:

| `type` | Values | Description |
|---|---|---|
| `exit_code` | `unit`, `code` | the unit ended with this exit code |
| `signal` | `unit`, `signal` | a signal ended the unit |
| `start_limit` | `unit` | the unit was started too often in a short time |
| `start_timeout` | `unit`, `seconds` | the unit wasn't ready in time |
| `unit_result` | `unit`, `result` | any other `Result` from `systemctl show` |
| `not_running` | `unit` | a unit that the step needs is off |
| `not_allowed` | | polkit doesn't allow the command |
| `systemctl` | `error` | `systemctl` didn't run or failed without a reason from the unit |
| `http_status` | `status`, `seconds` | the request returned this status |
| `no_answer` | `seconds` | the request wasn't answered |
| `connection_refused` | `seconds` | nothing listens on the port |
| `connection_failed` | `error`, `seconds` | the connection ended early |
| `invalid_answer` | `seconds` | `/whoami` didn't return an IPv4 address or Gluetun didn't return a status |
| `tunnel_status` | `status` | Gluetun runs, but its tunnel doesn't |
| `file` | `operation`, `file`, `error` | `jacktv` couldn't `read`, `write` or `remove` the file |
| `no_api_key` | `file` | the file doesn't have the API key for Gluetun |

`seconds` is the time that `jacktv` or systemd waited. It's `null` for a request that `jacktv` doesn't repeat and for a unit without a time limit in systemd.

### VPN and app checks

After all steps have finished, `jacktv` requests `/whoami` through the VPN every 30 seconds. It stops `jacktv-vpn` and the apps in these cases:

- 3 requests in a row don't return an IPv4 address within 10 seconds each.
- 1 request returns `JACKTV_PUBLIC_IP` or an address that isn't public.

The status is then `failed` at the step `check_address`.

After each request that returns the VPN's address, `jacktv` also looks at the units of Jackett, Postgres and JackUI. It starts an app again if its unit is off. The status stays `finished` and the VPN stays on. `jacktv` stops the apps but not `jacktv-vpn` in these cases:

- An app is off again after 3 restarts within 10 minutes. Restarts of all apps count together.
- A restart fails, for example because JackUI doesn't return status 200 within 120 seconds.

The status is then `failed` at the step `start_jackett` for Jackett or `start_jackui` for Postgres and JackUI.

After any of these failures, `jacktv` runs all steps again after 30 seconds, 1 minute, 2 minutes and then every 5 minutes until they finish. The setup page shows `Apps stopped` and the time until the next try. A new WireGuard file or `Try again` starts a run at once. If an app fails soon after a run has finished, the wait gets longer as if that run had failed too. The wait starts at 30 seconds again once the apps have run for 10 minutes without a restart or if the VPN stops working after a finished run.

`jacktv` also repeats a run that fails after a restart if `setup_finished` exists. It doesn't repeat a failed run with a new WireGuard file.

### Report

`Show report` on the setup page opens a text about the failed run that you can copy into a GitHub issue. `jacktv` doesn't send it anywhere. The report has:

- the versions of `jacktv`, the system and Podman and the processor type
- the failed step with its command and cause
- the time of each step
- the last 50 log lines of the failed step's unit and of another unit that caused the failure, if they have a [log file](#log-files)

`jacktv` replaces these values in the log lines and in the cause's `error` before it returns the report:

| Value | Replacement |
|---|---|
| values in `vpn.env`, `postgres.env` and `jackui.env` except `JACKUI_STREAM_MAX_GB` | name of the variable, like `<POSTGRES_PASSWORD>` |
| key in `jackett_api_key.txt` | `<JACKETT_API_KEY>` |
| keys in the WireGuard file | `<PrivateKey>`, `<PresharedKey>` or `<PublicKey>` |
| name and address of the VPN server | `<VPN server>` |
| addresses of the VPN connection | `<VPN address>` |
| `JACKTV_PUBLIC_IP` | `<server address>` |
| all other IP addresses except loopback addresses | `<address>` |
| names of `jacktv`'s accounts | `<account name>` |
| email addresses and links with a user name | `<account>` |
| links to other servers and links that can have a token | `<link>` |
| other words with at least 20 characters that have letters and digits | `<token>` |

`jacktv` leaves out the log lines and `error` if it can't read one of the files with private values. Read the report before you post it, because an app can log other private things like the title of a movie.

### Log files

Each unit writes its last 100 log lines to `/run/jacktv` when it stops, so `jacktv` doesn't need access to the journal. Only root and `jacktv` can open the folder. Its files are gone after a reboot.

| File in `/run/jacktv` | Content |
|---|---|
| `jacktv-vpn.log` | last run of Gluetun |
| `jacktv-postgres.log` | last run of JackUI's database |
| `jacktv-jackett.log` | last run of Jackett |
| `jacktv-jackui.log` | last run of JackUI |

The report only uses a file from the failed run.

## Build

You need [Rust](https://rust-lang.org), [Node.js](https://nodejs.org) 26 and [just](https://just.systems) to build `jacktv`.

```sh
just setup  # installs the web packages
just build
sudo install target/release/jacktv /usr/local/bin
sudo jacktv install
```

`just build-release` also adds the texts for `jacktv licenses`. It needs [cargo-about](https://github.com/EmbarkStudios/cargo-about).

## Checks

```sh
just check           # checks the formatting, lints and types
just test            # tests the setup page
just test debian_13  # builds jacktv, tests the release scripts and the units in containers, also works with ubuntu_26_04
```

The container tests need the `podman` command, the `wireguard` kernel module and Podman's socket in `DOCKER_HOST`, like `unix:///run/user/1000/podman/podman.sock`. The tests get their certificates from [Pebble](https://github.com/letsencrypt/pebble) instead of Let's Encrypt. They run one at a time. Set `RUST_TEST_THREADS=4` to run 4 at once, each one needs about 1.2 GB of memory.

## License

[0BSD](license.md). `jacktv licenses` prints the licenses of the packages in `jacktv`.
