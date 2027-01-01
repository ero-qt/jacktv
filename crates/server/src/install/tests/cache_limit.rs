use std::{
    fs::{self, Permissions},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

use tempfile::TempDir;

use super::owner;
use crate::install::{
    cache_limit::{GIB, calculate_limit, limit_cache, read_folder_bytes},
    owned_folder::OwnedFolder,
};

fn limit(data_dir: &Path, free_bytes: u64) -> String {
    let folder = OwnedFolder::find(data_dir, owner(data_dir))
        .unwrap()
        .unwrap();

    let mut output = String::new();
    limit_cache(&folder, || Ok(free_bytes), &mut |line| {
        output.push_str(line);
        output.push('\n');
    })
    .unwrap();
    output
}

fn read_settings(data_dir: &Path) -> String {
    fs::read_to_string(data_dir.join("jackui.env")).unwrap()
}

mod limit {
    use super::*;

    #[test]
    fn is_half_of_free_space() {
        assert_eq!([20, 41, 99].map(calculate_limit), [10, 20, 49]);
    }

    #[test]
    fn is_10_on_small_disk() {
        assert_eq!([0, 1, 19].map(calculate_limit), [10; 3]);
    }

    #[test]
    fn is_50_on_big_disk() {
        assert_eq!([100, 101, 4000, u64::MAX].map(calculate_limit), [50; 4]);
    }
}

mod existing_cache {
    use super::*;

    #[test]
    fn counts_files_in_subfolders() {
        let cache = TempDir::new().unwrap();
        let folder = cache.path().join("film");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("film.mkv"), vec![1; 1 << 20]).unwrap();

        let bytes = read_folder_bytes(cache.path()).unwrap();

        // accepts up to 1 MiB more because the folders need space too
        assert!((1 << 20..2 << 20).contains(&bytes), "{bytes}");
    }
}

mod first_run {
    use super::*;

    #[test]
    fn limits_cache() {
        let data_dir = TempDir::new().unwrap();
        let file = data_dir.path().join("jackui.env");
        fs::write(&file, "JACKUI_JWT_SECRET=secret\n").unwrap();

        let output = limit(data_dir.path(), 61 * GIB + GIB / 2);

        assert_eq!(
            read_settings(data_dir.path()),
            "JACKUI_JWT_SECRET=secret\nJACKUI_STREAM_MAX_GB=30\n"
        );
        assert_eq!(
            output,
            format!("Added JACKUI_STREAM_MAX_GB to '{}'.\n", file.display())
        );
    }
}

mod settings {
    use super::*;

    #[test]
    fn stay_the_same() {
        // the limit isn't set in any of these because Podman uses the last line with the exact name
        for text in [
            "# JACKUI_STREAM_MAX_GB=20\n",
            "JACKUI_STREAM_MAX_GB_OLD=20\n",
            "JACKUI_STREAM_MAX_GB=20\nJACKUI_STREAM_MAX_GB=\n",
            "JACKUI_STREAM_MAX_GB=\r\nJACKUI_JWT_SECRET=a=b\r\n",
        ] {
            let data_dir = TempDir::new().unwrap();
            fs::write(data_dir.path().join("jackui.env"), text).unwrap();

            limit(data_dir.path(), 60 * GIB);

            assert_eq!(
                read_settings(data_dir.path()),
                format!("{text}JACKUI_STREAM_MAX_GB=30\n")
            );
        }
    }

    #[test]
    fn without_line_break_stay_the_same() {
        let data_dir = TempDir::new().unwrap();
        fs::write(
            data_dir.path().join("jackui.env"),
            "JACKUI_JWT_SECRET=secret",
        )
        .unwrap();

        limit(data_dir.path(), 60 * GIB);

        assert_eq!(
            read_settings(data_dir.path()),
            "JACKUI_JWT_SECRET=secret\nJACKUI_STREAM_MAX_GB=30\n"
        );
    }

    #[test]
    fn stay_private() {
        let data_dir = TempDir::new().unwrap();
        let file = data_dir.path().join("jackui.env");
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();

        limit(data_dir.path(), 60 * GIB);

        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o600);
    }
}

mod unknown_free_space {
    use super::*;

    #[test]
    fn changes_nothing() {
        let data_dir = TempDir::new().unwrap();
        fs::write(data_dir.path().join("jackui.env"), "A=1\n").unwrap();
        let folder = OwnedFolder::find(data_dir.path(), owner(data_dir.path()))
            .unwrap()
            .unwrap();

        let find_free_bytes = || Err(io::Error::other("no free space"));
        let error = limit_cache(&folder, find_free_bytes, &mut |line| panic!("{line}"))
            .unwrap_err()
            .to_string();

        assert_eq!(error, "no free space");
        assert_eq!(read_settings(data_dir.path()), "A=1\n");
    }
}

mod second_run {
    use super::*;

    #[test]
    fn keeps_limit() {
        let data_dir = TempDir::new().unwrap();
        fs::write(data_dir.path().join("jackui.env"), "").unwrap();
        limit(data_dir.path(), 60 * GIB);

        let output = limit(data_dir.path(), 15 * GIB);

        assert_eq!(read_settings(data_dir.path()), "JACKUI_STREAM_MAX_GB=30\n");
        assert_eq!(output, "");
    }
}

mod own_value {
    use super::*;

    #[test]
    fn is_kept() {
        let data_dir = TempDir::new().unwrap();
        let file = data_dir.path().join("jackui.env");
        let folder = OwnedFolder::find(data_dir.path(), owner(data_dir.path()))
            .unwrap()
            .unwrap();

        for value in ["200", "0"] {
            let text = format!("JACKUI_STREAM_MAX_GB={value}\n");
            fs::write(&file, &text).unwrap();

            // returns an error for the free space because a file with a limit never reads it
            let find_free_bytes = || Err(io::Error::other("no free space"));
            limit_cache(&folder, find_free_bytes, &mut |line| panic!("{line}")).unwrap();

            assert_eq!(read_settings(data_dir.path()), text);
        }
    }

    #[test]
    fn is_replaced_if_empty() {
        let data_dir = TempDir::new().unwrap();
        fs::write(
            data_dir.path().join("jackui.env"),
            "JACKUI_STREAM_MAX_GB=\n",
        )
        .unwrap();

        limit(data_dir.path(), 60 * GIB);

        assert!(read_settings(data_dir.path()).ends_with("\nJACKUI_STREAM_MAX_GB=30\n"));
    }
}

mod small_disk {
    use super::*;

    #[test]
    fn shows_free_space() {
        let data_dir = TempDir::new().unwrap();
        fs::write(data_dir.path().join("jackui.env"), "").unwrap();

        let output = limit(data_dir.path(), 20 * GIB - 1);

        assert_eq!(read_settings(data_dir.path()), "JACKUI_STREAM_MAX_GB=10\n");
        assert!(
            output
                .contains("Only 19 GB is available for JackUI's cache. It can use up to 10 GB.\n"),
            "{output}"
        );
    }

    #[test]
    fn ends_at_20_gib() {
        let data_dir = TempDir::new().unwrap();
        fs::write(data_dir.path().join("jackui.env"), "").unwrap();

        let output = limit(data_dir.path(), 20 * GIB);

        assert_eq!(read_settings(data_dir.path()), "JACKUI_STREAM_MAX_GB=10\n");
        assert!(!output.contains("available"), "{output}");
    }
}
