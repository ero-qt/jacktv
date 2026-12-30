mod fakes;
mod status;
mod unsent_file;

use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    body::{Body, Bytes, HttpBody},
    http::{Method, Request, StatusCode, header},
};
use hyper::body::Frame;
use server::VPN_FILE;
use tokio::time::timeout;

use super::{Answer, PASSWORD, SESSION_COOKIE, Server, mode, send};

pub(crate) const FILE: &str = "\
[Interface]
PrivateKey = private+key/0=
Address = 10.0.0.2/32
DNS = 10.0.0.1

[Peer]
PublicKey = public+key/0=
AllowedIPs = 0.0.0.0/0
Endpoint = vpn.example.com:51820
";

struct Tokens {
    admin: String,
    friend: String,
}

impl Server {
    async fn with_admin_and_friend() -> (Self, Tokens) {
        let server = Self::with_links(&["admin", "friend"]);
        let admin = server.create("admin", "ada", PASSWORD).await;
        let friend = server.create("friend", "bob", PASSWORD).await;
        let tokens = Tokens {
            admin: admin.token().to_owned(),
            friend: friend.token().to_owned(),
        };

        (server, tokens)
    }

    pub(crate) async fn save_vpn_file(&self, token: &str, file: impl Into<Body>) -> Answer {
        self.send_vpn_request(Method::PUT, token, file.into()).await
    }

    pub(crate) async fn find_vpn_file(&self, token: &str) -> Answer {
        self.send_vpn_request(Method::GET, token, Body::empty())
            .await
    }

    async fn send_vpn_request(&self, method: Method, token: &str, body: Body) -> Answer {
        let request = Request::builder()
            .method(method)
            .uri("/api/vpn/file")
            .header(header::CONTENT_TYPE, "text/plain")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .body(body)
            .unwrap();

        send(self.app.clone(), request).await
    }

    fn vpn_file(&self) -> PathBuf {
        self.data_dir.path().join(VPN_FILE)
    }

    fn vpn_dir(&self) -> PathBuf {
        self.vpn_file().parent().unwrap().to_owned()
    }

    fn temporary_vpn_file(&self) -> PathBuf {
        self.vpn_dir().join("wg0.conf.new")
    }
}

async fn assert_saved<T: AsRef<[u8]>>(files: impl IntoIterator<Item = T>) {
    let (server, tokens) = Server::with_admin_and_friend().await;

    for file in files {
        let file = file.as_ref();
        let answer = server.save_vpn_file(&tokens.admin, file.to_vec()).await;

        let text = String::from_utf8_lossy(file);
        assert_eq!(answer.status, StatusCode::NO_CONTENT, "{text}");
        assert_eq!(answer.body, "");
        assert_eq!(fs::read(server.vpn_file()).unwrap(), file, "{text}");
    }
}

fn write_readable(file: &Path) {
    fs::write(file, "[Interface").unwrap();
    fs::set_permissions(file, Permissions::from_mode(0o644)).unwrap();
}

mod admin {
    use super::*;

    #[tokio::test]
    async fn saves_file() {
        assert_saved([FILE]).await;
    }

    #[tokio::test]
    async fn finds_saved_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        let before = server.find_vpn_file(&tokens.admin).await;
        server.save_vpn_file(&tokens.admin, FILE).await;
        let after = server.find_vpn_file(&tokens.admin).await;

        assert_eq!(before.status, StatusCode::NOT_FOUND);
        assert_eq!(after.status, StatusCode::NO_CONTENT);
        for answer in [before, after] {
            assert_eq!(answer.body, "");
            assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
        }
    }

    #[tokio::test]
    async fn replaces_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let new_file = FILE.replace("10.0.0.2", "10.0.0.3");

        server.save_vpn_file(&tokens.admin, FILE).await;
        let answer = server.save_vpn_file(&tokens.admin, new_file.clone()).await;

        assert_eq!(answer.status, StatusCode::NO_CONTENT);
        assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), new_file);
        assert!(!server.temporary_vpn_file().exists());
    }
}

mod friend {
    use super::*;

    #[tokio::test]
    async fn returns_403() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        // sends an incomplete file too because a friend gets 403 for any content
        for answer in [
            server.save_vpn_file(&tokens.friend, FILE).await,
            server.save_vpn_file(&tokens.friend, "").await,
            server.find_vpn_file(&tokens.friend).await,
        ] {
            assert_eq!(answer.status, StatusCode::FORBIDDEN);
            assert_eq!(answer.body, "");
        }
        assert!(!server.vpn_dir().exists());
    }
}

mod no_cookie {
    use super::*;

    #[tokio::test]
    async fn returns_401() {
        let (server, _) = Server::with_admin_and_friend().await;

        for method in [Method::PUT, Method::GET] {
            let request = Request::builder()
                .method(method)
                .uri("/api/vpn/file")
                .body(Body::from(FILE))
                .unwrap();
            let answer = send(server.app.clone(), request).await;

            assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
            assert_eq!(answer.body, "");
        }
        assert!(!server.vpn_dir().exists());
    }
}

mod endless_file {
    use super::*;

    struct EndlessFile;

    impl HttpBody for EndlessFile {
        type Data = Bytes;
        type Error = axum::Error;

        fn poll_frame(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
            Poll::Pending
        }
    }

    #[tokio::test(start_paused = true)]
    async fn returns_401_without_session() {
        let (server, _) = Server::with_admin_and_friend().await;

        assert_answered(&server, "unknown", StatusCode::UNAUTHORIZED).await;
    }

    #[tokio::test(start_paused = true)]
    async fn returns_403_for_friend() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        assert_answered(&server, &tokens.friend, StatusCode::FORBIDDEN).await;
    }

    async fn assert_answered(server: &Server, token: &str, status: StatusCode) {
        let upload = server.save_vpn_file(token, Body::new(EndlessFile));
        let answer = timeout(Duration::from_secs(10), upload).await;

        let answer = answer.expect("an answer before the end of the file");
        assert_eq!(answer.status, status);
        assert_eq!(answer.body, "");
    }
}

mod saved_file {
    use super::*;

    #[tokio::test]
    async fn is_private() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        server.save_vpn_file(&tokens.admin, FILE).await;

        assert_eq!(mode(&server.vpn_file()), 0o600);
        assert_eq!(mode(&server.vpn_dir()), 0o700);
    }

    #[tokio::test]
    async fn keeps_bytes() {
        let crlf = FILE.replace('\n', "\r\n");
        let byte_order_mark = format!("\u{feff}{FILE}");

        assert_saved([&crlf, FILE.trim_end(), &byte_order_mark]).await;
    }
}

mod incomplete_file {
    use super::*;

    #[tokio::test]
    async fn returns_missing_keys() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let file = FILE.replace("[Peer]", "[Other]");

        let answer = server.save_vpn_file(&tokens.admin, file).await;

        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(answer.body, r#"{"missing":["PublicKey","Endpoint"]}"#);
        assert!(!server.vpn_dir().exists());
    }
}

mod huge_file {
    use super::*;

    #[tokio::test]
    async fn returns_413() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let file = FILE.to_owned() + &"#".repeat(3 * 1024 * 1024);

        let answer = server.save_vpn_file(&tokens.admin, file.clone()).await;
        let friend = server.save_vpn_file(&tokens.friend, file).await;

        assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(friend.status, StatusCode::FORBIDDEN);
        assert!(!server.vpn_dir().exists());
    }
}

mod private_key {
    use super::*;

    #[tokio::test]
    async fn stays_out_of_answers() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        let incomplete = FILE.replace("Endpoint", "Other");

        let saved = server.save_vpn_file(&tokens.admin, FILE).await;
        let found = server.find_vpn_file(&tokens.admin).await;
        let missing = server.save_vpn_file(&tokens.admin, incomplete).await;
        fs::create_dir(server.temporary_vpn_file()).unwrap();
        let failed = server.save_vpn_file(&tokens.admin, FILE).await;

        for (answer, status) in [(saved, 204), (found, 204), (missing, 422), (failed, 500)] {
            assert_eq!(answer.status, status);
            assert!(!answer.body.contains("private+key"));
            assert!(!format!("{:?}", answer.headers).contains("private+key"));
        }
    }
}

mod failed_save {
    use super::*;

    #[tokio::test]
    async fn keeps_file() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        server.save_vpn_file(&tokens.admin, FILE).await;
        // a folder can't be replaced by the temporary file, not even by root
        fs::create_dir(server.temporary_vpn_file()).unwrap();

        let new_file = FILE.replace("10.0.0.2", "10.0.0.3");
        let answer = server.save_vpn_file(&tokens.admin, new_file).await;

        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
    }
}

mod blocked_folder {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        fs::write(server.vpn_dir(), "").unwrap();

        for answer in [
            server.save_vpn_file(&tokens.admin, FILE).await,
            server.find_vpn_file(&tokens.admin).await,
        ] {
            assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(answer.body, "");
        }
    }
}

mod readable_file {
    use super::*;

    #[tokio::test]
    async fn becomes_private() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        fs::create_dir(server.vpn_dir()).unwrap();
        write_readable(&server.vpn_file());

        server.save_vpn_file(&tokens.admin, FILE).await;

        assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
        assert_eq!(mode(&server.vpn_file()), 0o600);
    }
}

mod temporary_file_left {
    use super::*;

    #[tokio::test]
    async fn is_replaced() {
        let (server, tokens) = Server::with_admin_and_friend().await;
        fs::create_dir(server.vpn_dir()).unwrap();
        write_readable(&server.temporary_vpn_file());

        server.save_vpn_file(&tokens.admin, FILE).await;

        assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
        assert_eq!(mode(&server.vpn_file()), 0o600);
    }
}

mod saves_at_once {
    use super::*;

    #[tokio::test]
    async fn all_work() {
        let (server, tokens) = Server::with_admin_and_friend().await;

        for _ in 0..50 {
            let answers = tokio::join!(
                server.save_vpn_file(&tokens.admin, FILE),
                server.save_vpn_file(&tokens.admin, FILE),
                server.save_vpn_file(&tokens.admin, FILE),
                server.save_vpn_file(&tokens.admin, FILE),
            );

            for answer in <[_; 4]>::from(answers) {
                assert_eq!(answer.status, StatusCode::NO_CONTENT);
            }
            assert_eq!(fs::read_to_string(server.vpn_file()).unwrap(), FILE);
        }
    }
}
