use std::{
    env, io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

use server::{LocalSystem, Settings};
use tokio::net::TcpListener;

const DATA_DIR: &str = "/var/lib/jacktv";
const LOG_DIR: &str = "/run/jacktv";
const PORT: u16 = 8080;
const GLUETUN_CONTROL_PORT: u16 = 8000;
const GLUETUN_PROXY_PORT: u16 = 8888;
const JACKUI_PORT: u16 = 8989;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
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
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await?;

    axum::serve(listener, server::app(settings, LocalSystem)).await
}
