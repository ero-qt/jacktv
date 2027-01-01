use super::super::check_podman_version;

mod new_version {
    use super::*;

    #[test]
    fn is_accepted() {
        for version in ["5.4.0", "5.4.2", "5.10.0", "6.0.0", "5.8.0-dev", "5.5-rc1"] {
            let result = check_podman_version(&format!("podman version {version}\n"));

            assert!(result.is_ok(), "{version}");
        }
    }
}

mod old_version {
    use super::*;

    #[test]
    fn is_rejected() {
        for version in ["5.3.9", "5.3-rc1", "4.9.3", "5", "5.x", "unknown"] {
            let error = check_podman_version(&format!("podman version {version}\n")).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("'jacktv install' needs Podman 5.4 or newer, got '{version}'")
            );
        }
    }
}
