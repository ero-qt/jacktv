use std::{
    env,
    fs::{self, Permissions},
    io::{self, ErrorKind},
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use server::{LocalSystem, Settings};
use tokio::net::UnixListener;

const DATA_DIR: &str = "/var/lib/jacktv";
const LOG_DIR: &str = "/run/jacktv";
const SOCKET: &str = "/run/jacktv-socket/jacktv.sock";
const GLUETUN_CONTROL_PORT: u16 = 8000;
const GLUETUN_PROXY_PORT: u16 = 8888;
const JACKUI_PORT: u16 = 8989;

/// Serve jacktv's setup page
#[derive(Parser)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create the user, passwords and keys that jacktv needs
    Install,
}

fn main() -> io::Result<ExitCode> {
    match Arguments::parse().command {
        None => serve().map(|()| ExitCode::SUCCESS),
        Some(Command::Install) => Ok(install()),
    }
}

fn install() -> ExitCode {
    match server::install(Path::new(DATA_DIR), &mut |line| println!("{line}")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn serve() -> io::Result<()> {
    let public_ip = env::var("JACKTV_PUBLIC_IP")
        .ok()
        .and_then(|address| address.parse().ok());
    if public_ip.is_none() {
        eprintln!("can't test the VPN because JACKTV_PUBLIC_IP isn't an IPv4 address");
    }

    let settings = Settings {
        data_dir: PathBuf::from(DATA_DIR),
        log_dir: PathBuf::from(LOG_DIR),
        public_ip,
        gluetun_control: SocketAddr::from((Ipv4Addr::LOCALHOST, GLUETUN_CONTROL_PORT)),
        gluetun_proxy: SocketAddr::from((Ipv4Addr::LOCALHOST, GLUETUN_PROXY_PORT)),
        jackui: SocketAddr::from((Ipv4Addr::LOCALHOST, JACKUI_PORT)),
    };

    axum::serve(listen()?, server::app(settings, LocalSystem)).await
}

fn listen() -> io::Result<UnixListener> {
    // removes the socket of the last run because `bind` fails if the file exists
    match fs::remove_file(SOCKET) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let listener = UnixListener::bind(SOCKET)?;
    // lets Caddy connect through the group `root` because its container runs without capabilities
    fs::set_permissions(SOCKET, Permissions::from_mode(0o660))?;

    Ok(listener)
}
