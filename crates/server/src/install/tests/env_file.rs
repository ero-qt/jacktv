use std::{
    fs,
    net::Ipv4Addr,
    os::unix::fs::{MetadataExt, symlink},
    path::Path,
};

use tempfile::TempDir;

use super::owner;
use crate::{
    domain::{Domain, parse_domain},
    install::{PUBLIC_IP, find_changes, read_env_file, save_changes},
};

const ADDRESS: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 5);

fn save(env_dir: &Path) -> String {
    save_with_domain(env_dir, None)
}

fn save_with_domain(env_dir: &Path, domain: Option<&Domain>) -> String {
    let user = owner(env_dir.parent().unwrap());

    let mut output = String::new();
    let file = read_env_file(env_dir).unwrap();
    let changes = find_changes(&file, ADDRESS, domain);
    save_changes(env_dir, file, &changes, user, &mut |line| {
        output.push_str(line);
        output.push('\n');
    })
    .unwrap();
    output
}

mod missing_folder {
    use super::*;

    #[test]
    fn is_created() {
        let parent = TempDir::new().unwrap();
        let env_dir = parent.path().join("jacktv");

        let output = save(&env_dir);

        let file = env_dir.join("env");
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o7777;
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "JACKTV_PUBLIC_IP=203.0.113.5\n"
        );
        assert_eq!((mode(&env_dir), mode(&file)), (0o755, 0o644));
        assert_eq!(
            output,
            format!(
                "Created '{}'.\nSet JACKTV_PUBLIC_IP to 203.0.113.5 in '{}'.\n",
                env_dir.display(),
                file.display()
            )
        );
    }
}

mod old_address {
    use super::*;

    #[test]
    fn is_replaced() {
        let parent = TempDir::new().unwrap();
        let env_dir = parent.path().join("jacktv");
        fs::create_dir(&env_dir).unwrap();
        let file = env_dir.join("env");
        fs::write(
            &file,
            "# mine\nJACKTV_PUBLIC_IP=198.51.100.7\nTZ=Europe/Berlin",
        )
        .unwrap();

        let output = save(&env_dir);

        let text = "# mine\nTZ=Europe/Berlin\nJACKTV_PUBLIC_IP=203.0.113.5\n";
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        assert!(
            output.contains("Restart 'jacktv-caddy' and 'jacktv'"),
            "{output}"
        );

        assert_eq!(save(&env_dir), "");
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}

mod domain {
    use super::*;

    #[test]
    fn is_saved_with_address() {
        let parent = TempDir::new().unwrap();
        let env_dir = parent.path().join("jacktv");
        let domain = parse_domain("watch.example.com").unwrap();
        save(&env_dir);

        let output = save_with_domain(&env_dir, Some(&domain));

        let file = env_dir.join("env");
        let text = "JACKTV_PUBLIC_IP=203.0.113.5\nJACKTV_DOMAIN=watch.example.com\n";
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        assert_eq!(
            output,
            format!(
                "Set JACKTV_DOMAIN to watch.example.com in '{}'.\nRestart 'jacktv-caddy' because \
                 it only reads the domain when it starts.\n",
                file.display()
            )
        );

        // keeps the domain of a run without one
        for domain in [Some(&domain), None] {
            assert_eq!(save_with_domain(&env_dir, domain), "");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn replaces_old_domains() {
        let parent = TempDir::new().unwrap();
        let env_dir = parent.path().join("jacktv");
        fs::create_dir(&env_dir).unwrap();
        let file = env_dir.join("env");
        fs::write(
            &file,
            "JACKTV_DOMAIN=watch.example.com\n# my server\nJACKTV_PUBLIC_IP=198.51.100.7\n\
             JACKTV_DOMAIN=old.example.com",
        )
        .unwrap();
        let domain = parse_domain("watch.example.com").unwrap();

        let output = save_with_domain(&env_dir, Some(&domain));

        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "# my server\nJACKTV_PUBLIC_IP=203.0.113.5\nJACKTV_DOMAIN=watch.example.com\n"
        );
        assert_eq!(output.matches("Restart ").count(), 1, "{output}");
        assert!(
            output.contains("Restart 'jacktv-caddy' and 'jacktv'"),
            "{output}"
        );
    }
}

mod repeated_variable {
    use super::*;

    #[test]
    fn is_replaced() {
        let parent = TempDir::new().unwrap();
        let env_dir = parent.path().join("jacktv");
        fs::create_dir(&env_dir).unwrap();
        let file = env_dir.join("env");
        fs::write(
            &file,
            "JACKTV_PUBLIC_IP=203.0.113.5\r\n#JACKTV_PUBLIC_IP=1.1.1.1\r\n\
             JACKTV_PUBLIC_IP_OLD=1.1.1.1\r\nJACKTV_PUBLIC_IP=\r\n",
        )
        .unwrap();

        // systemd uses the last line, which is empty
        assert_eq!(read_env_file(&env_dir).unwrap().value(PUBLIC_IP), None);

        save(&env_dir);

        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "#JACKTV_PUBLIC_IP=1.1.1.1\r\nJACKTV_PUBLIC_IP_OLD=1.1.1.1\r\n\
             JACKTV_PUBLIC_IP=203.0.113.5\n"
        );
    }
}

mod symlink {
    use super::*;

    #[test]
    fn is_rejected() {
        let parent = TempDir::new().unwrap();
        let outside_file = parent.path().join("outside");
        fs::write(&outside_file, "JACKTV_PUBLIC_IP=203.0.113.5\n").unwrap();
        let env_dir = parent.path().join("jacktv");
        fs::create_dir(&env_dir).unwrap();
        let link = env_dir.join("env");
        symlink(&outside_file, &link).unwrap();

        let error = read_env_file(&env_dir).err().map(|error| error.to_string());

        assert_eq!(
            error,
            Some(format!("can't open '{}': it's a symlink", link.display()))
        );
    }
}
