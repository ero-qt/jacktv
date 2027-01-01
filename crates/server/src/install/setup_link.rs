use std::io;

use super::{PRIVATE_FOLDER_MODE, owned_folder::OwnedFolder, settings_files::PRIVATE_MODE};
use crate::{
    accounts::{ACCOUNTS_FILE, has_accounts},
    hex::{random_hex, sha256_hex},
    links::LINKS_DIR,
};

/// Creates the one-time link for the first account and returns its code. Returns `None` if there is
/// an account already.
pub(super) fn create_first_link(data_dir: &OwnedFolder) -> io::Result<Option<String>> {
    if let Some(accounts) = data_dir.read(ACCOUNTS_FILE)?
        && has_accounts(&data_dir.path(ACCOUNTS_FILE), &accounts)?
    {
        return Ok(None);
    }

    let (links_dir, _) = data_dir.create_folder(LINKS_DIR, PRIVATE_FOLDER_MODE)?;
    // all links are from earlier runs because only `jacktv install` creates links before the first
    // account
    links_dir.remove_files()?;

    let code = random_hex()?;
    links_dir.write(&sha256_hex(&code), "", PRIVATE_MODE)?;
    Ok(Some(code))
}
