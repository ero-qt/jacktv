use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use crate::hex::sha256_hex;

/// Name of the folder in the data folder that has 1 file per valid link.
pub const LINKS_DIR: &str = "links";

/// The file that makes a one-time link valid. Its file name is the hash of the link's code.
pub(crate) struct LinkFile {
    pub(crate) code_hash: String,
    pub(crate) path: PathBuf,
}

impl LinkFile {
    pub(crate) fn new(data_dir: &Path, code: &str) -> Self {
        let code_hash = sha256_hex(code);
        let path = data_dir.join(LINKS_DIR).join(&code_hash);

        Self { code_hash, path }
    }

    /// Checks whether the file exists. A folder with its name doesn't count.
    pub(crate) fn exists(&self) -> io::Result<bool> {
        match fs::metadata(&self.path) {
            Ok(metadata) => Ok(metadata.is_file()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}
