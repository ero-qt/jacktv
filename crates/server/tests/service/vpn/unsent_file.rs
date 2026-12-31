use std::{fs, net::Ipv4Addr};

use axum::http::StatusCode;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use super::FILE;
use crate::{SESSION_COOKIE, Server};

const FILE_SIZE: usize = 1000;

/// Sends the headers of an upload for a file of `FILE_SIZE` bytes. Uses a real connection because
/// the rest of the file only stays unread there.
async fn start_upload(server: &Server, token: &str, header: &str) -> TcpStream {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = server.app.clone();
    tokio::spawn(async { axum::serve(listener, app).await });

    let request = format!(
        "PUT /api/vpn/file HTTP/1.1\r\n\
         Host: example.com\r\n\
         Connection: close\r\n\
         Cookie: {SESSION_COOKIE}={token}\r\n\
         Content-Length: {FILE_SIZE}\r\n\
         {header}\r\n"
    );
    let mut connection = TcpStream::connect(address).await.unwrap();
    connection.write_all(request.as_bytes()).await.unwrap();
    connection
}

async fn read_status_line(connection: &mut TcpStream) -> String {
    let mut line = String::new();
    while !line.ends_with("\r\n") {
        line.push(connection.read_u8().await.unwrap().into());
    }
    line
}

mod no_admin {
    use super::*;

    #[tokio::test]
    async fn gets_refused() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        for (token, status) in [("unknown", "401"), (&tokens.friend, "403")] {
            // the server sends `100 Continue` as soon as it starts to read the file
            for header in ["", "Expect: 100-continue\r\n"] {
                let mut connection = start_upload(&server, token, header).await;
                let line = read_status_line(&mut connection).await;

                assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
            }
        }
    }
}

mod admin {
    use super::*;

    #[tokio::test]
    async fn may_send_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        let mut connection = start_upload(&server, &tokens.admin, "Expect: 100-continue\r\n").await;
        let line = read_status_line(&mut connection).await;

        assert_eq!(line, "HTTP/1.1 100 Continue\r\n");
    }

    #[tokio::test]
    async fn can_save_during_other_upload() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let mut connection = start_upload(&server, &tokens.admin, "Expect: 100-continue\r\n").await;
        read_status_line(&mut connection).await;

        let answer = server.save_vpn_file(&tokens.admin, FILE).await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }
}

mod cut_off_file {
    use super::*;

    #[tokio::test]
    async fn keeps_old_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        server.save_vpn_file(&tokens.admin, FILE).await;
        let new_file = FILE.replace("10.0.0.2", "10.0.0.3");

        let mut connection = start_upload(&server, &tokens.admin, "").await;
        connection.write_all(new_file.as_bytes()).await.unwrap();
        connection.shutdown().await.unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();

        assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
        assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
    }
}

mod logout_during_upload {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let file = format!("{FILE:#<FILE_SIZE$}");
        let mut connection = start_upload(&server, &tokens.admin, "Expect: 100-continue\r\n").await;
        let mut answer = read_status_line(&mut connection).await;
        assert_eq!(answer, "HTTP/1.1 100 Continue\r\n");

        server.log_out(&tokens.admin).await;
        connection.write_all(file.as_bytes()).await.unwrap();
        connection.read_to_string(&mut answer).await.unwrap();

        assert!(answer.contains("HTTP/1.1 401 "), "{answer}");
        assert!(!server.vpn_dir().exists());
    }
}
