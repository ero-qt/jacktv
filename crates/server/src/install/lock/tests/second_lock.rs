use super::super::lock;

#[test]
fn fails_until_first_ends() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("install.lock");
    let first = lock(&path).unwrap();

    let error = lock(&path).unwrap_err();
    drop(first);

    assert_eq!(error.to_string(), "'jacktv install' is already running");
    assert!(lock(&path).is_ok());
}
