use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use argon2::{Algorithm, Argon2, Params, PasswordHasher, Version, password_hash};
use serde::{Deserialize, Serialize};

use crate::links::LinkFile;

/// Name of the file in the data folder that has all accounts.
pub const ACCOUNTS_FILE: &str = "accounts.json";

const MIN_PASSWORD_CHARACTERS: usize = 12;

#[derive(Deserialize, Serialize)]
struct Account {
    name: String,
    admin: bool,
    password_hash: String,
    /// Hash of the code that created the account.
    link_hash: String,
}

pub(crate) enum AccountError {
    InvalidLink,
    WrongInput { name: bool, password: bool },
    NameTaken,
    Internal(io::Error),
}

impl From<io::Error> for AccountError {
    fn from(error: io::Error) -> Self {
        Self::Internal(error)
    }
}

pub(crate) struct Accounts {
    data_dir: PathBuf,
    creating: Mutex<()>,
}

impl Accounts {
    pub(crate) fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            creating: Mutex::new(()),
        }
    }

    pub(crate) fn check_link(&self, code: &str) -> Result<(), AccountError> {
        self.find_link(code).map(drop)
    }

    /// Creates an account and uses up the link. The first account is an admin.
    pub(crate) fn create(
        &self,
        code: &str,
        name: &str,
        password: &str,
    ) -> Result<(), AccountError> {
        // runs 1 call at a time because each hash needs 64 MiB of memory
        // and because 2 calls could use the same link or name
        let _creating = self.creating.lock().unwrap_or_else(PoisonError::into_inner);

        let (link_file, mut accounts) = self.find_link(code)?;

        let name = name.trim();
        let name_missing = name.is_empty();
        let password_short = password.chars().count() < MIN_PASSWORD_CHARACTERS;
        if name_missing || password_short {
            return Err(AccountError::WrongInput {
                name: name_missing,
                password: password_short,
            });
        }
        if accounts.iter().any(|account| account.name == name) {
            return Err(AccountError::NameTaken);
        }

        accounts.push(Account {
            name: name.to_owned(),
            admin: accounts.is_empty(),
            password_hash: hash_password(password).map_err(io::Error::other)?,
            link_hash: link_file.code_hash.clone(),
        });
        self.save(&accounts)?;

        // only logs a failure because the saved account's `link_hash` already makes the link invalid
        if let Err(error) = self.remove_link(&link_file) {
            eprintln!(
                "can't remove the used link '{}': {error}",
                link_file.code_hash
            );
        }

        Ok(())
    }

    /// Finds the file of a valid link and reads the accounts. A link that created an account is
    /// invalid even if its file still exists, for example after a crash.
    fn find_link(&self, code: &str) -> Result<(LinkFile, Vec<Account>), AccountError> {
        let accounts = self.read()?;
        let link_file = LinkFile::new(&self.data_dir, code);

        let is_used = accounts
            .iter()
            .any(|account| account.link_hash == link_file.code_hash);
        if is_used || !link_file.path.try_exists()? {
            return Err(AccountError::InvalidLink);
        }

        Ok((link_file, accounts))
    }

    fn read(&self) -> io::Result<Vec<Account>> {
        let path = self.data_dir.join(ACCOUNTS_FILE);

        match fs::read(&path) {
            Ok(json) => serde_json::from_slice(&json).map_err(|error| {
                // leaves out the error's text because it can repeat a password hash
                io::Error::other(format!(
                    "'{}' is broken at line {}, column {}",
                    path.display(),
                    error.line(),
                    error.column()
                ))
            }),
            // returns the error for a symlink to a missing file because that is a broken setup
            Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
                Ok(Vec::new())
            }
            Err(error) => Err(error),
        }
    }

    fn save(&self, accounts: &[Account]) -> io::Result<()> {
        let temporary_path = self.data_dir.join(format!("{ACCOUNTS_FILE}.new"));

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
        temporary_file.write_all(&serde_json::to_vec_pretty(accounts)?)?;
        temporary_file.sync_all()?;

        fs::rename(&temporary_path, self.data_dir.join(ACCOUNTS_FILE))
    }

    fn remove_link(&self, link_file: &LinkFile) -> io::Result<()> {
        // syncs the renamed accounts file first because a crash could otherwise lose the account
        // and the link
        File::open(&self.data_dir)?.sync_all()?;

        fs::remove_file(&link_file.path)
    }
}

fn hash_password(password: &str) -> password_hash::Result<String> {
    // second recommended option of RFC 9106, section 4
    let params = Params::new(64 * 1024, 3, 4, None)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    Ok(argon2.hash_password(password.as_bytes())?.to_string())
}
