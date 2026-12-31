use std::{fs, os::unix::fs::symlink};

use super::super::lock;

#[test]
fn is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("install.lock");
    let target = folder.path().join("target");
    fs::write(&target, "content").unwrap();
    symlink(&target, &path).unwrap();

    let error = lock(&path).unwrap_err();

    assert!(
        error
            .to_string()
            .starts_with(&format!("can't open '{}': ", path.display())),
        "{error}"
    );
    assert_eq!(fs::read_to_string(target).unwrap(), "content");
}
