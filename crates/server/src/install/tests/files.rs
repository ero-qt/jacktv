use std::{
    fs::{self, Permissions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

use tempfile::TempDir;

use super::try_install;
use crate::install::owned_folder::temporary_name;

const FILES: [&str; 4] = [
    "vpn.env",
    "postgres.env",
    "jackui.env",
    "jackett_api_key.txt",
];

fn install(data_dir: &Path) -> String {
    try_install(data_dir).unwrap()
}

fn read_files(data_dir: &Path) -> [String; 4] {
    FILES.map(|file| fs::read_to_string(data_dir.join(file)).unwrap_or_default())
}

fn read_values(data_dir: &Path, file: &str, variable: &str) -> Vec<String> {
    fs::read_to_string(data_dir.join(file))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(variable)?.strip_prefix('='))
        .map(str::to_owned)
        .collect()
}

fn read_value(data_dir: &Path, file: &str, variable: &str) -> String {
    let values = read_values(data_dir, file, variable);
    assert_eq!(values.len(), 1, "{variable}");

    values[0].clone()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o7777
}

mod fresh_folder {
    use super::*;

    #[test]
    fn has_all_settings() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");

        let output = install(&data_dir);

        let database_password = read_value(&data_dir, "postgres.env", "POSTGRES_PASSWORD");
        let jackett_key = fs::read_to_string(data_dir.join("jackett_api_key.txt")).unwrap();
        let role = read_value(
            &data_dir,
            "vpn.env",
            "HTTP_CONTROL_SERVER_AUTH_DEFAULT_ROLE",
        );
        let role: serde_json::Value = serde_json::from_str(&role).unwrap();
        assert_eq!(role["auth"], "apikey");
        assert_eq!(
            read_value(&data_dir, "jackui.env", "JACKUI_PG_PASSWORD"),
            database_password
        );
        assert_eq!(
            read_value(&data_dir, "jackui.env", "JACKETT_API_KEY"),
            jackett_key
        );

        let mut secrets = vec![
            database_password,
            jackett_key,
            role["apikey"].as_str().unwrap().to_owned(),
            read_value(&data_dir, "jackui.env", "JACKUI_ADMIN_PASSWORD"),
            read_value(&data_dir, "jackui.env", "JACKUI_JWT_SECRET"),
        ];
        for secret in &secrets {
            assert_eq!(secret.len(), 64);
            assert!(!output.contains(secret), "{output}");
        }
        secrets.sort();
        secrets.dedup();
        assert_eq!(secrets.len(), 5);
    }

    #[test]
    fn is_private() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");

        install(&data_dir);

        let modes = [
            "",
            "wireguard",
            "vpn.env",
            "postgres.env",
            "jackui.env",
            "jackett_api_key.txt",
        ]
        .map(|file| mode(&data_dir.join(file)));
        assert_eq!(modes, [0o700, 0o700, 0o600, 0o600, 0o600, 0o644]);
    }
}

mod second_run {
    use super::*;

    #[test]
    fn keeps_passwords() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        install(&data_dir);
        let first_files = read_files(&data_dir);
        assert!(first_files.iter().all(|file| !file.is_empty()));

        let output = install(&data_dir);

        assert_eq!(read_files(&data_dir), first_files);
        assert_eq!(
            output,
            format!("All passwords and keys are in '{}'.\n", data_dir.display())
        );
    }

    #[test]
    fn keeps_wireguard_file() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        install(&data_dir);
        let file = data_dir.join("wireguard/wg0.conf");
        fs::write(&file, "[Interface]\n").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();

        let output = install(&data_dir);

        assert_eq!(fs::read_to_string(&file).unwrap(), "[Interface]\n");
        assert_eq!(mode(&file), 0o600);
        assert!(output.contains("wg0.conf"), "{output}");
    }
}

mod stopped_run {
    use super::*;

    #[test]
    fn keeps_shared_values() {
        for missing_file in FILES {
            let parent = TempDir::new().unwrap();
            let data_dir = parent.path().join("jacktv");
            install(&data_dir);
            let password = read_value(&data_dir, "postgres.env", "POSTGRES_PASSWORD");
            let key = read_value(&data_dir, "jackui.env", "JACKETT_API_KEY");
            fs::remove_file(data_dir.join(missing_file)).unwrap();
            // a run that stopped while it wrote a file leaves a part of the file behind
            let part = data_dir.join(temporary_name(missing_file));
            fs::write(&part, "part").unwrap();

            install(&data_dir);

            for (file, variable, value) in [
                ("postgres.env", "POSTGRES_PASSWORD", &password),
                ("jackui.env", "JACKUI_PG_PASSWORD", &password),
                ("jackui.env", "JACKETT_API_KEY", &key),
            ] {
                assert_eq!(&read_value(&data_dir, file, variable), value);
            }
            assert_eq!(
                fs::read_to_string(data_dir.join("jackett_api_key.txt")).unwrap(),
                key
            );
            assert!(!part.exists());
        }
    }

    #[test]
    fn keeps_password_of_first_file() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        // stops the run after `postgres.env` because root can't replace this folder with a file
        let blocker = data_dir.join(temporary_name("jackui.env"));
        fs::create_dir_all(&blocker).unwrap();
        let error = try_install(&data_dir).unwrap_err();
        assert!(
            error.starts_with(&format!("can't remove '{}': ", blocker.display())),
            "{error}"
        );
        let password = read_value(&data_dir, "postgres.env", "POSTGRES_PASSWORD");
        fs::remove_dir(&blocker).unwrap();

        install(&data_dir);

        for (file, variable) in [
            ("postgres.env", "POSTGRES_PASSWORD"),
            ("jackui.env", "JACKUI_PG_PASSWORD"),
        ] {
            assert_eq!(read_value(&data_dir, file, variable), password);
        }
    }
}

mod draft {
    use super::*;

    #[test]
    fn stays() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let draft = data_dir.join("jackui.env.new");
        fs::create_dir(&data_dir).unwrap();
        fs::write(&draft, "draft").unwrap();

        install(&data_dir);

        assert_eq!(fs::read_to_string(&draft).unwrap(), "draft");
    }
}

mod own_variables {
    use super::*;

    #[test]
    fn stay() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let own_lines = "# mine\nTZ=Europe/Berlin\nJACKUI_ADMIN_PASSWORD=own password";
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackui.env"), own_lines).unwrap();

        let output = install(&data_dir);

        let [_, _, jackui_env, _] = read_files(&data_dir);
        assert!(
            jackui_env.starts_with(&format!("{own_lines}\nJACKUI_PG_PASSWORD=")),
            "{jackui_env}"
        );
        assert_eq!(jackui_env.lines().count(), 6);
        assert!(
            output.contains("Added JACKUI_PG_PASSWORD, JACKUI_JWT_SECRET, JACKETT_API_KEY to"),
            "{output}"
        );
    }
}

mod empty_variable {
    use super::*;

    #[test]
    fn gets_value() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("postgres.env"), "POSTGRES_PASSWORD=\n").unwrap();

        install(&data_dir);

        let values = read_values(&data_dir, "postgres.env", "POSTGRES_PASSWORD");
        assert_eq!(
            values.last(),
            Some(&read_value(&data_dir, "jackui.env", "JACKUI_PG_PASSWORD"))
        );
    }
}

mod different_values {
    use super::*;

    #[test]
    fn use_the_value_of_jackui() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        for (file, text) in [
            ("postgres.env", "POSTGRES_PASSWORD=old-password\n"),
            ("jackett_api_key.txt", "old-key"),
            (
                "jackui.env",
                "JACKUI_PG_PASSWORD=used-password\nJACKETT_API_KEY=used-key\n",
            ),
        ] {
            fs::write(data_dir.join(file), text).unwrap();
        }

        let output = install(&data_dir);

        let [_, postgres_env, jackui_env, jackett_key] = read_files(&data_dir);
        assert_eq!(
            postgres_env,
            "# POSTGRES_PASSWORD=old-password\nPOSTGRES_PASSWORD=used-password\n"
        );
        assert_eq!(jackett_key, "used-key");
        assert!(
            jackui_env.starts_with("JACKUI_PG_PASSWORD=used-password\nJACKETT_API_KEY=used-key\n")
        );
        for text in ["JACKUI_PG_PASSWORD", "JACKETT_API_KEY"] {
            assert!(
                output.contains(&format!("with the value of {text}")),
                "{output}"
            );
        }
        for secret in ["old-password", "used-password", "old-key", "used-key"] {
            assert!(!output.contains(secret), "{output}");
        }
    }
}

mod replaced_value {
    use super::*;

    #[test]
    fn stays_in_next_run() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        install(&data_dir);
        // has 2 passwords and no line break at the end
        fs::write(
            data_dir.join("postgres.env"),
            "POSTGRES_PASSWORD=first\n  POSTGRES_PASSWORD=second",
        )
        .unwrap();
        fs::write(data_dir.join("jackett_api_key.txt"), "old-key").unwrap();
        install(&data_dir);
        let files = read_files(&data_dir);
        let password = read_value(&data_dir, "jackui.env", "JACKUI_PG_PASSWORD");
        assert_eq!(
            files[1],
            format!(
                "# POSTGRES_PASSWORD=first\n#   POSTGRES_PASSWORD=second\nPOSTGRES_PASSWORD={password}\n"
            )
        );

        let output = install(&data_dir);

        assert_eq!(read_files(&data_dir), files);
        assert_eq!(output.lines().count(), 1, "{output}");
    }
}

mod repeated_variable {
    use super::*;

    #[test]
    fn uses_last_value() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let postgres_env = "POSTGRES_PASSWORD=unused\nPOSTGRES_PASSWORD=used\n";
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("postgres.env"), postgres_env).unwrap();

        install(&data_dir);

        assert_eq!(read_files(&data_dir)[1], postgres_env);
        assert_eq!(
            read_value(&data_dir, "jackui.env", "JACKUI_PG_PASSWORD"),
            "used"
        );
    }
}

mod similar_lines {
    use super::*;

    #[test]
    fn have_no_value() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let lines = "#JACKUI_PG_PASSWORD=comment\n\
                     JACKUI_PG_PASSWORD_OLD=longer\n\
                     MY_JACKUI_PG_PASSWORD=prefix\n\
                     JACKUI_PG_PASSWORD\n";
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackui.env"), lines).unwrap();

        install(&data_dir);

        assert!(read_files(&data_dir)[2].starts_with(lines));
        assert_eq!(
            read_value(&data_dir, "jackui.env", "JACKUI_PG_PASSWORD"),
            read_value(&data_dir, "postgres.env", "POSTGRES_PASSWORD")
        );
    }
}

mod space_after_name {
    use super::*;

    #[test]
    fn is_not_the_variable() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackui.env"), "JACKUI_JWT_SECRET =old\n").unwrap();

        let output = install(&data_dir);

        // the container gets a variable whose name ends in a space
        assert!(output.contains("JACKUI_JWT_SECRET"), "{output}");
        assert_eq!(
            read_values(&data_dir, "jackui.env", "JACKUI_JWT_SECRET").len(),
            1
        );
    }
}

mod windows_line_breaks {
    use super::*;

    #[test]
    fn are_not_part_of_value() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let jackui_env = "JACKUI_PG_PASSWORD=a=b #c\r\nJACKETT_API_KEY=key\r\n";
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackui.env"), jackui_env).unwrap();

        install(&data_dir);

        let [_, postgres_env, new_jackui_env, jackett_key] = read_files(&data_dir);
        assert_eq!(postgres_env, "POSTGRES_PASSWORD=a=b #c\n");
        assert_eq!(jackett_key, "key");
        assert!(new_jackui_env.starts_with(jackui_env));
    }
}

mod unreadable_text {
    use super::*;

    #[test]
    fn stops_before_first_change() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        fs::write(
            data_dir.join("jackett_api_key.txt"),
            b"private-key\xff".as_slice(),
        )
        .unwrap();

        let error = try_install(&data_dir).unwrap_err();

        assert!(error.contains("jackett_api_key.txt"), "{error}");
        assert!(!error.contains("private-key"), "{error}");
        assert!(!data_dir.join("vpn.env").exists());
    }
}

mod jackett_key_with_line_break {
    use super::*;

    #[test]
    fn loses_line_break() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackett_api_key.txt"), "key\n").unwrap();

        let output = install(&data_dir);

        let [_, _, _, jackett_key] = read_files(&data_dir);
        assert_eq!(jackett_key, "key");
        assert_eq!(
            read_value(&data_dir, "jackui.env", "JACKETT_API_KEY"),
            "key"
        );
        assert!(
            output.contains("Removed the line break after the key from"),
            "{output}"
        );
        assert!(!output.contains("Replaced"), "{output}");
    }
}

mod jackett_key_with_second_line {
    use super::*;

    #[test]
    fn loses_second_line() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        fs::create_dir(&data_dir).unwrap();
        fs::write(data_dir.join("jackett_api_key.txt"), "key\nnote").unwrap();

        let output = install(&data_dir);

        assert_eq!(read_files(&data_dir)[3], "key");
        assert!(
            output.contains("Removed everything except the key from"),
            "{output}"
        );
    }
}
