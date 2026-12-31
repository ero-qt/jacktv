use std::{
    fs::{self, Permissions},
    os::unix::{
        fs::{MetadataExt, PermissionsExt, symlink},
        net::UnixListener,
    },
    path::PathBuf,
};

use rustix::fs::{CWD, FileType, Mode, mknodat};
use tempfile::TempDir;

use super::try_install;
use crate::install::private_folder::{check_hard_link_protection, temporary_name};

const OUTSIDE_TEXT: &str = "JACKUI_JWT_SECRET=outside";

struct Folders {
    parent: TempDir,
    data_dir: PathBuf,
    outside_file: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let outside_file = parent.path().join("outside");
        fs::create_dir(&data_dir).unwrap();
        fs::write(&outside_file, OUTSIDE_TEXT).unwrap();
        fs::set_permissions(&outside_file, Permissions::from_mode(0o640)).unwrap();

        Self {
            parent,
            data_dir,
            outside_file,
        }
    }

    fn assert_outside_file_unchanged(&self) {
        let mode = fs::metadata(&self.outside_file).unwrap().mode() & 0o7777;

        assert_eq!(
            fs::read_to_string(&self.outside_file).unwrap(),
            OUTSIDE_TEXT
        );
        assert_eq!(mode, 0o640);
    }
}

mod symlink {
    use super::*;

    #[test]
    fn is_rejected() {
        for file in [
            "vpn.env",
            "postgres.env",
            "jackui.env",
            "jackett_api_key.txt",
            "wireguard/wg0.conf",
        ] {
            let folders = Folders::new();
            fs::create_dir(folders.data_dir.join("wireguard")).unwrap();
            let link = folders.data_dir.join(file);
            symlink(&folders.outside_file, &link).unwrap();

            let error = try_install(&folders.data_dir).unwrap_err();

            assert_eq!(
                error,
                format!("can't open '{}': it's a symlink", link.display())
            );
            folders.assert_outside_file_unchanged();
        }
    }

    #[test]
    fn for_folder_is_rejected() {
        let folders = Folders::new();
        let outside_folder = folders.parent.path().join("folder");
        fs::create_dir(&outside_folder).unwrap();
        fs::set_permissions(&outside_folder, Permissions::from_mode(0o755)).unwrap();
        let link = folders.data_dir.join("wireguard");
        symlink(&outside_folder, &link).unwrap();

        let error = try_install(&folders.data_dir).unwrap_err();

        assert_eq!(
            error,
            format!("can't open '{}': it's a symlink", link.display())
        );
        let mode = fs::metadata(&outside_folder).unwrap().mode() & 0o7777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn for_temporary_file_is_replaced() {
        let folders = Folders::new();
        symlink(
            &folders.outside_file,
            folders.data_dir.join(temporary_name("jackui.env")),
        )
        .unwrap();

        try_install(&folders.data_dir).unwrap();

        folders.assert_outside_file_unchanged();
        let file = fs::symlink_metadata(folders.data_dir.join("jackui.env")).unwrap();
        assert!(file.is_file());
    }
}

mod hard_link {
    use super::*;

    #[test]
    fn is_rejected() {
        let folders = Folders::new();
        let link = folders.data_dir.join("jackui.env");
        fs::hard_link(&folders.outside_file, &link).unwrap();

        let error = try_install(&folders.data_dir).unwrap_err();

        assert_eq!(
            error,
            format!(
                "can't open '{}': the file has more than 1 hard link",
                link.display()
            )
        );
        folders.assert_outside_file_unchanged();
    }

    #[test]
    fn for_temporary_file_is_replaced() {
        let folders = Folders::new();
        let link = folders.data_dir.join(temporary_name("jackett_api_key.txt"));
        fs::hard_link(&folders.outside_file, link).unwrap();

        try_install(&folders.data_dir).unwrap();

        folders.assert_outside_file_unchanged();
    }
}

mod hard_link_protection {
    use super::*;

    #[test]
    fn has_to_be_on() {
        let folder = TempDir::new().unwrap();
        let setting = folder.path().join("protected_hardlinks");

        fs::write(&setting, "1\n").unwrap();
        check_hard_link_protection(&setting).unwrap();

        fs::write(&setting, "0\n").unwrap();
        let error = check_hard_link_protection(&setting)
            .unwrap_err()
            .to_string();
        assert!(error.contains("fs.protected_hardlinks"), "{error}");

        fs::remove_file(&setting).unwrap();
        let error = check_hard_link_protection(&setting)
            .unwrap_err()
            .to_string();
        assert!(error.contains(setting.to_str().unwrap()), "{error}");
    }
}

mod other_file_type {
    use super::*;

    #[test]
    fn is_rejected() {
        let folders = Folders::new();
        let path = folders.data_dir.join("vpn.env");
        let expected_error = format!("can't open '{}': it isn't a regular file", path.display());
        fs::create_dir(&path).unwrap();
        assert_eq!(try_install(&folders.data_dir).unwrap_err(), expected_error);

        fs::remove_dir(&path).unwrap();
        let _socket = UnixListener::bind(&path).unwrap();
        assert_eq!(try_install(&folders.data_dir).unwrap_err(), expected_error);
    }

    #[test]
    fn fifo_is_rejected() {
        let folders = Folders::new();
        let fifo = folders.data_dir.join("jackui.env");
        mknodat(CWD, &fifo, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();

        let error = try_install(&folders.data_dir).unwrap_err();

        assert!(error.ends_with("it isn't a regular file"), "{error}");
    }

    #[test]
    fn for_folder_is_rejected() {
        let folders = Folders::new();
        let file = folders.data_dir.join("wireguard");
        fs::write(&file, "").unwrap();

        let error = try_install(&folders.data_dir).unwrap_err();

        assert_eq!(
            error,
            format!("can't open '{}': it isn't a folder", file.display())
        );
    }
}
