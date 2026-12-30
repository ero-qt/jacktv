use std::{io, net::SocketAddr, time::Duration};

use axum::http::{Request, Response};
use hyper::{body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

pub(crate) const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) async fn send(
    address: SocketAddr,
    request: Request<String>,
) -> io::Result<Response<Incoming>> {
    let connection = TokioIo::new(TcpStream::connect(address).await?);
    let (mut sender, connection) = http1::handshake(connection)
        .await
        .map_err(io::Error::other)?;
    // ends when `sender` and the response are dropped
    tokio::spawn(connection);

    sender.send_request(request).await.map_err(io::Error::other)
}
