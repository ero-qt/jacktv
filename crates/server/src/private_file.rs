use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};

/// Reads a JSON file. A missing file has the default value.
pub(crate) fn read<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(json) => parse(path, &json),
        // returns the error for a symlink to a missing file because that is a broken setup
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            Ok(T::default())
        }
        Err(error) => Err(error),
    }
}

/// Parses the content of a JSON file. `path` only goes into the error.
pub(crate) fn parse<T: DeserializeOwned>(path: &Path, json: &[u8]) -> io::Result<T> {
    serde_json::from_slice(json).map_err(|error| {
        // leaves out the error's text because it can repeat content of the file
        io::Error::other(format!(
            "'{}' is broken at line {}, column {}",
            path.display(),
            error.line(),
            error.column()
        ))
    })
}

/// Replaces a JSON file like `save_bytes`.
pub(crate) fn save<T: Serialize + ?Sized>(path: &Path, value: &T) -> io::Result<()> {
    save_bytes(path, &serde_json::to_vec_pretty(value)?)
}

/// Replaces a file in 1 step. Only the user that runs the program can read the file.
pub(crate) fn save_bytes(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary_path = path.with_added_extension("new");

    // removes a leftover file first because `mode` only applies to new files
    match fs::remove_file(&temporary_path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut temporary_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary_path)?;
    temporary_file.write_all(content)?;
    temporary_file.sync_all()?;

    fs::rename(&temporary_path, path)
}
