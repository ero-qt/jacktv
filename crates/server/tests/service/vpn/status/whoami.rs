use tokio::time::Instant;

use super::{
    ADDRESS_NOT_HIDDEN, CONNECTED, NO_CONNECTION, Setup, TRAFFIC_WITHOUT_VPN, assert_failure,
    file_with_address,
};
use crate::vpn::fakes::{Behavior, PROXY_ERROR, PUBLIC_IP, VPN_ADDRESS, ok, response};

mod own_address {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let behaviors = [
            (PUBLIC_IP.to_string(), VPN_ADDRESS.to_owned()),
            (VPN_ADDRESS.to_owned(), PUBLIC_IP.to_string()),
        ]
        .map(|(before_cut, after_cut)| Behavior {
            before_cut: Some(ok(&before_cut)),
            after_cut: Some(ok(&after_cut)),
            ..Behavior::default()
        });

        assert_failure(behaviors, ADDRESS_NOT_HIDDEN).await;
    }
}

mod garbage_answer {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let behaviors = [
            ok("<!doctype html>"),
            ok(""),
            ok("198.51.100.7\n"),
            ok("2001:db8::7"),
            ok("::ffff:198.51.100.7"),
            ok("198.051.100.7"),
            ok("198.51.100.7, 192.0.2.1"),
            ok(&"1".repeat(20_000_000)),
            response(500, VPN_ADDRESS),
            response(404, VPN_ADDRESS),
            response(203, VPN_ADDRESS),
            response(302, VPN_ADDRESS),
            "HTTP/1.1 204 No Content\r\n\r\n".to_owned(),
            format!(
                "HTTP/1.1 200 OK\r\nOther: {}\r\n\r\n",
                "1".repeat(2_000_000)
            ),
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n198.51.\r\n".to_owned(),
            format!("HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n{VPN_ADDRESS}"),
            "HTTP/1.1 200".to_owned(),
            String::new(),
        ]
        .map(|answer| Behavior {
            before_cut: Some(answer),
            ..Behavior::default()
        });

        assert_failure(behaviors, NO_CONNECTION).await;
    }
}

mod answer_during_cut {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let behaviors = [
            ok(VPN_ADDRESS),
            ok(&PUBLIC_IP.to_string()),
            ok("<!doctype html>"),
            response(404, ""),
            response(302, ""),
            response(502, ""),
            // comes from the server behind the proxy because the proxy's own error has another body
            response(500, ""),
            response(500, VPN_ADDRESS),
            response(500, &format!("{PROXY_ERROR}{VPN_ADDRESS}")),
            // never sends the promised body
            "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n".to_owned(),
            "HTTP/1.1 500 Error\r\nContent-Length: 20\r\n\r\n".to_owned(),
        ]
        .map(|answer| Behavior {
            during_cut: Some(answer),
            ..Behavior::default()
        });

        assert_failure(behaviors, TRAFFIC_WITHOUT_VPN).await;
    }
}

mod silence_during_cut {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn passes() {
        let setup = Setup::new(Behavior {
            during_cut: None,
            ..Behavior::default()
        })
        .await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, CONNECTED);
    }
}

mod vpn_gone_after_cut {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        for after_cut in [None, Some(response(500, PROXY_ERROR))] {
            let start = Instant::now();
            let behavior = Behavior {
                after_cut,
                ..Behavior::default()
            };
            assert_failure([behavior], NO_CONNECTION).await;

            assert_eq!(start.elapsed().as_secs(), 60);
        }
    }
}

mod silent_proxy {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        let start = Instant::now();
        let behavior = Behavior {
            before_cut: None,
            ..Behavior::default()
        };
        assert_failure([behavior], NO_CONNECTION).await;

        assert_eq!(start.elapsed().as_secs(), 10);
    }
}
