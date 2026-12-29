use std::{io, path::Path};

use serde::Serialize;

/// Name of the file in the data folder that exists when the server has a setup code.
pub const CODE_HASH_FILE: &str = "setup-code.sha256";

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    AwaitingCode,
    AwaitingOwner,
}

#[derive(Serialize)]
pub(crate) struct SetupState {
    pub(crate) stage: Stage,
}

pub(crate) fn read_stage(data_dir: &Path) -> io::Result<Stage> {
    if data_dir.join(CODE_HASH_FILE).try_exists()? {
        Ok(Stage::AwaitingOwner)
    } else {
        Ok(Stage::AwaitingCode)
    }
}
