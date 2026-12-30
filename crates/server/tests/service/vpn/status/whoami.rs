use tokio::time::Instant;

use super::{CONNECTED, Setup, assert_failure, file_with_address};
use crate::vpn::fakes::{Behavior, PROXY_ERROR, PUBLIC_IP, VPN_ADDRESS, ok, response};

mod own_address {
    use super::*;

    #[tokio::test]
    async fn fails() {
        let own_address = Some(ok(&PUBLIC_IP.to_string()));

        assert_failure(
            [Behavior {
                before_stop: own_address.clone(),
                ..Behavior::default()
            }],
            "check_address request_through_vpn: address_not_hidden",
        )
        .await;
        assert_failure(
            [Behavior {
                after_restart: own_address,
                ..Behavior::default()
            }],
            "check_kill_switch request_through_vpn: address_not_hidden",
        )
        .await;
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
            before_stop: Some(answer),
            ..Behavior::default()
        });

        assert_failure(
            behaviors,
            "check_address request_through_vpn: no_connection",
        )
        .await;
    }
}

mod answer_without_tunnel {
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
            without_tunnel: Some(answer),
            ..Behavior::default()
        });

        assert_failure(
            behaviors,
            "check_kill_switch request_without_tunnel: kill_switch_failed",
        )
        .await;
    }
}

mod silence_without_tunnel {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn passes() {
        let setup = Setup::new(Behavior {
            without_tunnel: None,
            ..Behavior::default()
        })
        .await;

        setup.save(&file_with_address()).await;

        assert_eq!(setup.result().await, CONNECTED);
    }
}

mod vpn_gone_after_restart {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn fails() {
        for after_restart in [None, Some(response(500, PROXY_ERROR))] {
            let start = Instant::now();
            let behavior = Behavior {
                after_restart,
                ..Behavior::default()
            };
            assert_failure(
                [behavior],
                "check_kill_switch request_through_vpn: no_connection",
            )
            .await;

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
            before_stop: None,
            ..Behavior::default()
        };
        assert_failure(
            [behavior],
            "check_address request_through_vpn: no_connection",
        )
        .await;

        assert_eq!(start.elapsed().as_secs(), 10);
    }
}
