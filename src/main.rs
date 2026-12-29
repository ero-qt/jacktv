use std::{io, net::Ipv4Addr, path::PathBuf};

use tokio::net::TcpListener;

const DATA_DIR: &str = "/var/lib/jacktv";
const PORT: u16 = 8080;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await?;

    axum::serve(listener, jacktv::app(PathBuf::from(DATA_DIR))).await
}
