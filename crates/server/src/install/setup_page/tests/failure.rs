use super::super::describe_failure;

const URL: &str = "https://jacktv.example.com";
const CURL_ERROR: &str = "curl: (7) Failed to connect to jacktv.example.com port 443";
const PORTS: &str = "TCP ports 80 and 443 have to be reachable from the internet. Run 'sudo jacktv \
                     install' again after you've fixed it.";

mod with_caddy_error {
    use super::*;

    #[test]
    fn shows_it_with_ports() {
        assert_eq!(
            describe_failure(URL, Some("HTTP 400 - port 80"), CURL_ERROR),
            format!(
                "{URL} doesn't answer with a valid certificate\n\nCaddy: HTTP 400 - port 80\n\n{PORTS}"
            )
        );
    }
}

mod without_caddy_error {
    use super::*;

    #[test]
    fn shows_curl_error_with_ports() {
        assert_eq!(
            describe_failure(URL, None, CURL_ERROR),
            format!("{URL} doesn't answer\n\n{CURL_ERROR}\n\n{PORTS}")
        );
    }
}
