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
use server::{Domain, InstallError, LocalSystem, Settings, parse_domain, parse_public_ip};
use tokio::net::UnixListener;

const DATA_DIR: &str = "/var/lib/jacktv";
const ENV_DIR: &str = "/etc/jacktv";
const LOG_DIR: &str = "/run/jacktv";
const SOCKET: &str = "/run/jacktv-socket/jacktv.sock";
const GLUETUN_CONTROL_PORT: u16 = 8000;
const GLUETUN_PROXY_PORT: u16 = 8888;
const JACKUI_PORT: u16 = 8989;
/// Exit code that shells use for a program that Ctrl+C has ended.
const CANCELED: u8 = 130;

/// Serve jacktv's setup page
#[derive(Parser)]
#[command(name = "jacktv", version)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Install or update jacktv's units and settings and start the setup page
    Install {
        /// Public IPv4 address of this server
        #[arg(long, value_name = "ADDRESS", value_parser = parse_public_ip)]
        public_ip: Option<Ipv4Addr>,
        /// Domain for the setup page, like jacktv.example.com
        #[arg(long, value_name = "DOMAIN", value_parser = parse_domain)]
        domain: Option<Domain>,
    },
    /// Print the licenses of the packages in jacktv
    Licenses,
}

fn main() -> io::Result<ExitCode> {
    match Arguments::parse().command {
        None => serve().map(|()| ExitCode::SUCCESS),
        Some(Command::Install { public_ip, domain }) => Ok(install(public_ip, domain)),
        Some(Command::Licenses) => Ok(print_licenses()),
    }
}

fn install(public_ip: Option<Ipv4Addr>, domain: Option<Domain>) -> ExitCode {
    let result = server::install(
        Path::new(DATA_DIR),
        Path::new(ENV_DIR),
        public_ip,
        domain,
        &mut |line| println!("{line}"),
    );

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(InstallError::Canceled) => {
            eprintln!("Canceled. The units and settings are unchanged.");
            ExitCode::from(CANCELED)
        }
        Err(InstallError::Interrupted) => {
            eprintln!(
                "Canceled. Everything that was installed stays. Run 'sudo jacktv install' again to \
                 finish."
            );
            ExitCode::from(CANCELED)
        }
        Err(InstallError::Failed(error)) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_licenses() -> ExitCode {
    match server::write_license_notices(&mut io::stdout()) {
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
