use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};

use super::{Answer, get, get_ok, send};

const NO_DATA_DIR: &str = "";

async fn get_index() -> Answer {
    let index = get(Path::new(NO_DATA_DIR), "/").await;
    assert_eq!(
        index.status,
        StatusCode::OK,
        "build the page first: npm --prefix web run build"
    );
    index
}

mod index {
    use super::*;

    #[tokio::test]
    async fn is_html() {
        let index = get_index().await;

        assert_eq!(index.headers[header::CONTENT_TYPE], "text/html");
        assert!(index.body.starts_with("<!doctype html>"));
    }

    #[tokio::test]
    async fn ignores_query() {
        let index = get_index().await;

        let with_query = get_ok(Path::new(NO_DATA_DIR), "/?reload=1").await;

        assert_eq!(with_query.body, index.body);
    }

    #[tokio::test]
    async fn loads_scripts() {
        assert_loads(".js", "text/javascript").await;
    }

    #[tokio::test]
    async fn loads_styles() {
        assert_loads(".css", "text/css").await;
    }

    // browsers would block these parts because of the `Content-Security-Policy`
    #[tokio::test]
    async fn has_no_blocked_parts() {
        let index = get_index().await;

        for script in index.body.split("<script").skip(1) {
            let (attributes, content) = script.split_once('>').unwrap();
            assert!(attributes.contains(" src=\"/"), "{attributes}");
            assert!(content.starts_with("</script>"), "{content}");
        }
        assert!(!index.body.contains("<style"));
        assert!(!index.body.contains(" style="));

        // the script has the HTML of the components
        for address in addresses(&index, ".js") {
            let script = get_ok(Path::new(NO_DATA_DIR), address).await;
            assert!(!script.body.contains(" style="), "{address}");
        }

        for address in addresses(&index, ".css") {
            let styles = get_ok(Path::new(NO_DATA_DIR), address).await;
            for part in ["url(", "@import"] {
                assert!(!styles.body.contains(part), "{address}: {part}");
            }
        }
    }

    async fn assert_loads(extension: &str, content_type: &str) {
        let index = get_index().await;

        for address in addresses(&index, extension) {
            assert!(address.starts_with("/assets/"), "{address}");

            let file = get_ok(Path::new(NO_DATA_DIR), address).await;
            assert_eq!(file.headers[header::CONTENT_TYPE], content_type);
        }
    }

    fn addresses<'a>(index: &'a Answer, extension: &str) -> Vec<&'a str> {
        let addresses: Vec<&str> = index
            .body
            .split('"')
            .filter(|part| part.ends_with(extension))
            .collect();
        assert!(!addresses.is_empty(), "no {extension} file in the page");
        addresses
    }
}

mod unknown_address {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let answer = get(Path::new(NO_DATA_DIR), "/unknown").await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
}

mod old_state_address {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        let answer = get(Path::new(NO_DATA_DIR), "/api/state").await;

        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
}

mod address_outside_page {
    use super::*;

    #[tokio::test]
    async fn returns_404() {
        for address in [
            "/../../Cargo.toml",
            "/%2e%2e/%2e%2e/Cargo.toml",
            "/assets/../../../Cargo.toml",
            concat!("/", env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        ] {
            let answer = get(Path::new(NO_DATA_DIR), address).await;

            assert_eq!(answer.status, StatusCode::NOT_FOUND, "{address}");
        }
    }
}

mod any_answer {
    use super::*;

    #[tokio::test]
    async fn cannot_be_framed() {
        for (request, answer) in all_kinds().await {
            let policy = read_policy(&request, &answer);

            assert!(policy.contains(&"frame-ancestors 'none'"), "{request}");
        }
    }

    #[tokio::test]
    async fn only_allows_own_files() {
        for (request, answer) in all_kinds().await {
            let policy = read_policy(&request, &answer);

            assert!(policy.contains(&"default-src 'none'"), "{request}");
            for directive in policy {
                let (_, sources) = directive.split_once(' ').unwrap();
                assert!(["'none'", "'self'"].contains(&sources), "{directive}");
            }
        }
    }

    // browsers only use the first directive with the same name
    #[tokio::test]
    async fn sets_directives_once() {
        for (request, answer) in all_kinds().await {
            let policy = read_policy(&request, &answer);

            let names = policy.iter().filter_map(|part| part.split(' ').next());
            let unique: HashSet<&str> = names.collect();
            assert_eq!(unique.len(), policy.len(), "{request}");
            // `default-src` doesn't cover them
            for directive in ["base-uri 'none'", "form-action 'none'"] {
                assert!(policy.contains(&directive), "{request}: {directive}");
            }
        }
    }

    #[tokio::test]
    async fn forbids_guessing_content_type() {
        for (request, answer) in all_kinds().await {
            let options = answer.headers.get(header::X_CONTENT_TYPE_OPTIONS);

            assert_eq!(options.unwrap(), "nosniff", "{request}");
        }
    }

    fn read_policy<'a>(request: &str, answer: &'a Answer) -> Vec<&'a str> {
        let policy = answer.headers.get(header::CONTENT_SECURITY_POLICY);
        let policy = policy.unwrap_or_else(|| panic!("no policy: {request}"));

        policy.to_str().unwrap().split("; ").collect()
    }

    async fn all_kinds() -> Vec<(String, Answer)> {
        let index = get_index().await;
        let script = index
            .body
            .split('"')
            .find(|part| part.ends_with(".js"))
            .unwrap();

        let mut answers = Vec::new();
        for (method, address, status) in [
            ("GET", "/", StatusCode::OK),
            ("HEAD", "/", StatusCode::OK),
            ("GET", script, StatusCode::OK),
            ("GET", "/unknown", StatusCode::NOT_FOUND),
            ("POST", "/", StatusCode::METHOD_NOT_ALLOWED),
            ("POST", "/api/logout", StatusCode::NO_CONTENT),
            ("GET", "/api/me", StatusCode::UNAUTHORIZED),
            ("PUT", "/api/vpn/file", StatusCode::UNAUTHORIZED),
            ("POST", "/api/login", StatusCode::UNSUPPORTED_MEDIA_TYPE),
            ("GET", "/api/unknown", StatusCode::NOT_FOUND),
            ("GET", "/api/login", StatusCode::METHOD_NOT_ALLOWED),
        ] {
            let request = Request::builder().method(method).uri(address);
            let request = request.body(Body::empty()).unwrap();
            let answer = send(server::app(PathBuf::new()), request).await;

            assert_eq!(answer.status, status, "{method} {address}");
            answers.push((format!("{method} {address}"), answer));
        }
        answers
    }
}
