use super::super::check_podman_candidate;

fn policy(candidate: &str) -> String {
    format!(
        "podman:\n  Installed: (none)\n  Candidate: {candidate}\n  Version table:\n     \
         4.3.1+ds1-8 500\n"
    )
}

mod new_version {
    use super::*;

    #[test]
    fn is_accepted() {
        for candidate in ["5.4.2+ds1-2+b2", "5.7.0+ds2-3build1", "4:5.5.0-1"] {
            assert!(
                check_podman_candidate(&policy(candidate)).is_ok(),
                "{candidate}"
            );
        }
    }
}

mod old_version {
    use super::*;

    #[test]
    fn is_rejected() {
        let error = check_podman_candidate(&policy("4.9.3+ds1-1")).unwrap_err();

        assert_eq!(
            error.to_string(),
            "'jacktv install' needs Podman 5.4 or newer, but apt only has '4.9.3+ds1-1'"
        );
    }

    #[test]
    fn is_rejected_with_epoch() {
        assert!(check_podman_candidate(&policy("4:4.6.2-0debian12+obs1.1")).is_err());
    }
}

mod no_version {
    use super::*;

    #[test]
    fn is_left_to_apt() {
        assert!(check_podman_candidate("").is_ok());
        assert!(check_podman_candidate(&policy("(none)")).is_ok());
    }
}
