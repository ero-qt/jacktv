use axum::http::HeaderValue;

use crate::vpn::gluetun::read_key;

mod valid_file {
    use super::*;

    #[test]
    fn has_key() {
        let variable = "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE";

        for env in [
            format!("OTHER=1\r\n{variable}={{\"apikey\":\"control-key\"}}\r\n"),
            format!("{variable}={{\"apikey\":\"control\\u002dkey\"}}"),
            format!("{variable}={{\"apikey\":\"old\"}}\n{variable}={{\"apikey\":\"control-key\"}}"),
        ] {
            assert_eq!(
                read_key(&env),
                Some(HeaderValue::from_static("control-key")),
                "{env}"
            );
        }
    }
}

mod broken_file {
    use super::*;

    #[test]
    fn has_no_key() {
        for env in [
            "",
            "OTHER=1\n",
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={}\n",
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE=control-key\n",
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE='{\"apikey\":\"control-key\"}'\n",
            r#"HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE={"apikey":"control\nkey"}"#,
        ] {
            assert_eq!(read_key(env), None, "{env}");
        }
    }
}
