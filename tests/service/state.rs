use std::{
    fs::{self, Permissions},
    os::unix::fs::{PermissionsExt, symlink},
};

use axum::http::{StatusCode, header};
use jacktv::CODE_HASH_FILE;
use tempfile::tempdir;

use super::{get, get_from, get_ok};

mod any_stage {
    use super::*;

    #[tokio::test]
    async fn is_not_cached() {
        let data_dir = tempdir().unwrap();

        let state = get_ok(data_dir.path(), "/api/state").await;

        assert_eq!(state.headers[header::CACHE_CONTROL], "no-store");
    }
}

mod code_file_exists {
    use super::*;

    #[tokio::test]
    async fn awaits_owner() {
        let data_dir = tempdir().unwrap();
        fs::write(data_dir.path().join(CODE_HASH_FILE), "").unwrap();

        let state = get_ok(data_dir.path(), "/api/state").await;

        assert_eq!(state.body, r#"{"stage":"awaiting_owner"}"#);
    }
}

mod code_file_is_broken_link {
    use super::*;

    #[tokio::test]
    async fn awaits_code() {
        let data_dir = tempdir().unwrap();
        symlink("missing", data_dir.path().join(CODE_HASH_FILE)).unwrap();

        let state = get_ok(data_dir.path(), "/api/state").await;

        assert_eq!(state.body, r#"{"stage":"awaiting_code"}"#);
    }
}

mod code_file_changes {
    use super::*;

    #[tokio::test]
    async fn state_follows() {
        let data_dir = tempdir().unwrap();
        let code_file = data_dir.path().join(CODE_HASH_FILE);
        let app = jacktv::app(data_dir.path().to_path_buf());

        let before = get_from(app.clone(), "/api/state").await;
        fs::write(&code_file, "").unwrap();
        let written = get_from(app.clone(), "/api/state").await;
        fs::remove_file(&code_file).unwrap();
        let removed = get_from(app, "/api/state").await;

        assert_eq!(before.body, r#"{"stage":"awaiting_code"}"#);
        assert_eq!(written.body, r#"{"stage":"awaiting_owner"}"#);
        assert_eq!(removed.body, r#"{"stage":"awaiting_code"}"#);
    }
}

mod data_dir_empty {
    use super::*;

    #[tokio::test]
    async fn awaits_code() {
        let data_dir = tempdir().unwrap();

        let state = get_ok(data_dir.path(), "/api/state").await;

        assert_eq!(state.body, r#"{"stage":"awaiting_code"}"#);
    }
}

mod data_dir_missing {
    use super::*;

    #[tokio::test]
    async fn awaits_code() {
        let parent = tempdir().unwrap();

        let state = get_ok(&parent.path().join("missing"), "/api/state").await;

        assert_eq!(state.body, r#"{"stage":"awaiting_code"}"#);
    }
}

mod data_dir_locked {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let parent = tempdir().unwrap();
        let locked = parent.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();

        // skips the check for root because file modes don't stop root
        if fs::read_dir(&locked).is_ok() {
            return;
        }

        let state = get(&locked, "/api/state").await;
        // unlocks the folder because `tempdir` can't delete a locked one
        fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();

        assert_eq!(state.status, StatusCode::INTERNAL_SERVER_ERROR);
    }
}

mod data_dir_is_file {
    use super::*;

    #[tokio::test]
    async fn returns_500() {
        let parent = tempdir().unwrap();
        let file = parent.path().join("file");
        fs::write(&file, "").unwrap();

        let state = get(&file, "/api/state").await;

        assert_eq!(state.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(state.body, "");
    }
}
