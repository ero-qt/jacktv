use super::super::find_caddy_error;

const HOST: &str = "jacktv.example.com";

fn failed_certificate(host: &str, error: &str) -> String {
    format!(
        r#"{{"level":"error","logger":"tls.obtain","msg":"could not get certificate from issuer","identifier":"{host}","error":"{error}"}}"#
    )
}

mod failed_certificate {
    use super::*;

    #[test]
    fn returns_last_error_of_host() {
        let log = [
            "0123abc".to_owned(),
            failed_certificate(HOST, "HTTP 403 - port 443"),
            failed_certificate(HOST, "HTTP 429 - too many certificates"),
            failed_certificate("203.0.113.5", "HTTP 400 - port 80"),
            r#"{"level":"error","msg":"will retry","error":"[jacktv.example.com] Obtain"}"#
                .to_owned(),
            r#"{"level":"info","msg":"done waiting"}"#.to_owned(),
        ]
        .join("\n");

        assert_eq!(
            find_caddy_error(&log, HOST).as_deref(),
            Some("HTTP 429 - too many certificates")
        );
    }
}

mod failed_start {
    use super::*;

    #[test]
    fn returns_error() {
        let log = "{\"level\":\"info\",\"msg\":\"using config\"}\n\
                   Error: loading initial config: listen tcp 0.0.0.0:80: bind: address already in use\n";

        assert_eq!(
            find_caddy_error(log, HOST).as_deref(),
            Some("loading initial config: listen tcp 0.0.0.0:80: bind: address already in use")
        );
    }
}

mod obtained_certificate {
    use super::*;

    #[test]
    fn hides_old_error() {
        let log = [
            failed_certificate(HOST, "HTTP 400 - port 80"),
            format!(
                r#"{{"level":"info","logger":"tls.obtain","msg":"certificate obtained successfully","identifier":"{HOST}"}}"#
            ),
        ]
        .join("\n");

        assert_eq!(find_caddy_error(&log, HOST), None);
    }

    #[test]
    fn of_other_host_keeps_error() {
        let log = [
            failed_certificate(HOST, "HTTP 400 - port 80"),
            r#"{"level":"info","msg":"certificate obtained successfully","identifier":"203.0.113.5"}"#
                .to_owned(),
        ]
        .join("\n");

        assert_eq!(
            find_caddy_error(&log, HOST).as_deref(),
            Some("HTTP 400 - port 80")
        );
    }
}

mod no_error {
    use super::*;

    #[test]
    fn returns_nothing() {
        for log in ["", "0123abc\n{\"level\":\"info\",\"msg\":\"serving\"}\n"] {
            assert_eq!(find_caddy_error(log, HOST), None);
        }
    }
}
