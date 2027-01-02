use std::{fs, os::unix::fs::symlink, path::Path};

use tempfile::TempDir;

use super::{super::create_data_dir, owner};
use crate::{hex::sha256_hex, install::setup_link::create_first_link};

fn create_link(data_dir: &Path) -> Result<Option<String>, String> {
    let user = owner(data_dir.parent().unwrap());
    let folder = create_data_dir(data_dir, user, &mut |_| {}).unwrap();

    create_first_link(&folder).map_err(|error| error.to_string())
}

fn list_links(data_dir: &Path) -> Vec<String> {
    fs::read_dir(data_dir.join("links"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

mod no_account {
    use super::*;

    #[test]
    fn replaces_old_links() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let old_code = create_link(&data_dir).unwrap();
        fs::write(data_dir.join("accounts.json"), "[]").unwrap();

        let code = create_link(&data_dir).unwrap().unwrap();

        assert_ne!(Some(&code), old_code.as_ref());
        assert_eq!(list_links(&data_dir), [sha256_hex(&code)]);
    }
}

mod planted_folder {
    use super::*;

    #[test]
    fn keeps_target() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let target = parent.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("file"), "").unwrap();
        fs::create_dir(&data_dir).unwrap();
        symlink(&target, data_dir.join("links")).unwrap();

        let error = create_link(&data_dir).unwrap_err();

        assert!(error.ends_with("it's a symlink"), "{error}");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }
}

mod planted_link {
    use super::*;

    #[test]
    fn keeps_target() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let target = parent.path().join("target");
        fs::write(&target, "content").unwrap();
        fs::create_dir_all(data_dir.join("links")).unwrap();
        symlink(&target, data_dir.join("links/planted")).unwrap();

        let code = create_link(&data_dir).unwrap().unwrap();

        assert_eq!(list_links(&data_dir), [sha256_hex(&code)]);
        assert_eq!(fs::read_to_string(&target).unwrap(), "content");
    }
}

mod folder_in_links {
    use super::*;

    #[test]
    fn is_kept() {
        let parent = TempDir::new().unwrap();
        let data_dir = parent.path().join("jacktv");
        let old_code = create_link(&data_dir).unwrap().unwrap();
        fs::create_dir(data_dir.join("links/folder")).unwrap();

        let code = create_link(&data_dir).unwrap().unwrap();

        let links = list_links(&data_dir);
        assert!(links.contains(&"folder".to_owned()), "{links:?}");
        assert!(links.contains(&sha256_hex(&code)), "{links:?}");
        assert!(!links.contains(&sha256_hex(&old_code)), "{links:?}");
    }
}

mod broken_accounts {
    use super::*;

    #[test]
    fn keeps_links() {
        for accounts in ["", "[", "{}", "[]]"] {
            let parent = TempDir::new().unwrap();
            let data_dir = parent.path().join("jacktv");
            let code = create_link(&data_dir).unwrap().unwrap();
            fs::write(data_dir.join("accounts.json"), accounts).unwrap();

            let error = create_link(&data_dir).unwrap_err();

            assert!(
                error.contains("accounts.json' is broken at line"),
                "{error}"
            );
            assert_eq!(list_links(&data_dir), [sha256_hex(&code)]);
        }
    }
}
