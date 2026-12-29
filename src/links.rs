use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Name of the folder in the data folder that has 1 file per valid link.
pub const LINKS_DIR: &str = "links";

/// The file that makes a one-time link valid. Its file name is the hash of the link's code.
pub(crate) struct LinkFile {
    pub(crate) code_hash: String,
    pub(crate) path: PathBuf,
}

impl LinkFile {
    pub(crate) fn new(data_dir: &Path, code: &str) -> Self {
        let code_hash: String = Sha256::digest(code)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let path = data_dir.join(LINKS_DIR).join(&code_hash);

        Self { code_hash, path }
    }
}
