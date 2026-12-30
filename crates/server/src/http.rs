use std::{io, net::SocketAddr, time::Duration};

use axum::http::{Request, Response};
use hyper::{body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use tokio::{
    net::TcpStream,
    time::{Instant, sleep, timeout, timeout_at},
};

use crate::cause::Cause;

pub(crate) const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

pub(crate) enum RequestError {
    Status(u16),
    InvalidAnswer,
    NoAnswer,
    Refused,
    Failed(String),
}

impl RequestError {
    /// Adds the time that all attempts had together to the error. `limit` is `None` for a single
    /// request.
    pub(crate) fn into_cause(self, limit: Option<Duration>) -> Cause {
        let seconds = limit.map(|limit| limit.as_secs());

        match self {
            Self::Status(status) => Cause::HttpStatus { status, seconds },
            Self::InvalidAnswer => Cause::InvalidAnswer { seconds },
            Self::NoAnswer => Cause::NoAnswer {
                seconds: limit.unwrap_or(ANSWER_TIMEOUT).as_secs(),
            },
            Self::Refused => Cause::ConnectionRefused { seconds },
            Self::Failed(error) => Cause::ConnectionFailed { error, seconds },
        }
    }
}

impl From<io::Error> for RequestError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::ConnectionRefused {
            Self::Refused
        } else {
            Self::Failed(error.to_string())
        }
    }
}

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

pub(crate) async fn wait_for_answer<T>(
    answer: impl Future<Output = Result<T, RequestError>>,
) -> Result<T, Cause> {
    limit_time(answer)
        .await
        .map_err(|error| error.into_cause(None))
}

/// Repeats a request until it succeeds or the time since `start` reaches the limit. Returns the
/// last error.
pub(crate) async fn repeat_until_answer<T, F>(
    start: Instant,
    limit: Duration,
    request: impl Fn() -> F,
) -> Result<T, Cause>
where
    F: Future<Output = Result<T, RequestError>>,
{
    let mut last_error = RequestError::NoAnswer;

    let attempts = async {
        loop {
            match limit_time(request()).await {
                Ok(answer) => return answer,
                Err(error) => last_error = error,
            }
            sleep(RETRY_INTERVAL).await;
        }
    };
    let answer = timeout_at(start + limit, attempts).await;

    answer.map_err(|_| last_error.into_cause(Some(limit)))
}

async fn limit_time<T>(
    answer: impl Future<Output = Result<T, RequestError>>,
) -> Result<T, RequestError> {
    timeout(ANSWER_TIMEOUT, answer)
        .await
        .unwrap_or(Err(RequestError::NoAnswer))
}
