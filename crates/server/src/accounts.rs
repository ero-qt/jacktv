use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use argon2::{Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version, password_hash};
use serde::{Deserialize, Serialize};

use crate::{ApiError, hex::random_hex, links::LinkFile, private_file};

/// Name of the file in the data folder that has all accounts.
pub const ACCOUNTS_FILE: &str = "accounts.json";

const MIN_PASSWORD_CHARACTERS: usize = 12;

#[derive(Deserialize, Serialize)]
struct Account {
    /// Random, because a new account can get the name and link of a deleted account.
    id: String,
    name: String,
    admin: bool,
    password_hash: String,
    /// Hash of the code that created the account.
    link_hash: String,
}

#[derive(Serialize)]
pub(crate) struct Profile {
    name: String,
    pub(crate) admin: bool,
}

pub(crate) struct Accounts {
    data_dir: PathBuf,
    // only allows 1 hash at a time because each hash needs 64 MiB of memory
    hashing: Mutex<()>,
}

impl Accounts {
    pub(crate) fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            hashing: Mutex::new(()),
        }
    }

    pub(crate) fn check_link(&self, code: &str) -> Result<(), ApiError> {
        self.find_link(code).map(drop)
    }

    /// Creates an account, uses up the link and returns the account's `id`. The first account is
    /// an admin.
    pub(crate) fn create(
        &self,
        code: &str,
        name: &str,
        password: &str,
    ) -> Result<String, ApiError> {
        // locks before reading because 2 calls at once could use the same link or name
        let _hashing = self.hashing.lock().unwrap_or_else(PoisonError::into_inner);

        let (link_file, mut accounts) = self.find_link(code)?;

        let name = name.trim();
        let name_missing = name.is_empty();
        let password_short = password.chars().count() < MIN_PASSWORD_CHARACTERS;
        if name_missing || password_short {
            return Err(ApiError::WrongInput {
                name: name_missing,
                password: password_short,
            });
        }
        if accounts.iter().any(|account| account.name == name) {
            return Err(ApiError::NameTaken);
        }

        let id = random_hex()?;
        accounts.push(Account {
            id: id.clone(),
            name: name.to_owned(),
            admin: accounts.is_empty(),
            password_hash: hash_password(password).map_err(io::Error::other)?,
            link_hash: link_file.code_hash.clone(),
        });
        private_file::save(&self.data_dir.join(ACCOUNTS_FILE), &accounts)?;

        // only logs a failure because the saved account's `link_hash` already makes the link invalid
        if let Err(error) = self.remove_link(&link_file) {
            eprintln!(
                "can't remove the used link '{}': {error}",
                link_file.code_hash
            );
        }

        Ok(id)
    }

    /// Returns the account's `id` if the name and password are right.
    pub(crate) fn log_in(&self, name: &str, password: &str) -> io::Result<Option<String>> {
        let _hashing = self.hashing.lock().unwrap_or_else(PoisonError::into_inner);

        let name = name.trim();
        let account = self
            .read()?
            .into_iter()
            .find(|account| account.name == name);

        let Some(account) = account else {
            // hashes the password anyway because people could otherwise find names by the time a
            // login takes
            hash_password(password).map_err(io::Error::other)?;
            return Ok(None);
        };

        // `verify_password` uses the parameters in the stored hash instead of `default`
        match Argon2::default().verify_password(password.as_bytes(), account.password_hash.as_str())
        {
            Ok(()) => Ok(Some(account.id)),
            Err(password_hash::Error::PasswordInvalid) => Ok(None),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    pub(crate) fn find(&self, id: &str) -> io::Result<Option<Profile>> {
        let account = self.read()?.into_iter().find(|account| account.id == id);

        Ok(account.map(|Account { name, admin, .. }| Profile { name, admin }))
    }

    /// Finds the file of a valid link and reads the accounts. A link that created an account is
    /// invalid even if its file still exists, for example after a crash.
    fn find_link(&self, code: &str) -> Result<(LinkFile, Vec<Account>), ApiError> {
        let accounts = self.read()?;
        let link_file = LinkFile::new(&self.data_dir, code);

        let is_used = accounts
            .iter()
            .any(|account| account.link_hash == link_file.code_hash);
        if is_used || !link_file.exists()? {
            return Err(ApiError::InvalidLink);
        }

        Ok((link_file, accounts))
    }

    fn read(&self) -> io::Result<Vec<Account>> {
        read_accounts(&self.data_dir)
    }

    fn remove_link(&self, link_file: &LinkFile) -> io::Result<()> {
        // syncs the renamed accounts file first because a crash could otherwise lose the account
        // and the link
        File::open(&self.data_dir)?.sync_all()?;

        fs::remove_file(&link_file.path)
    }
}

pub(crate) fn read_names(data_dir: &Path) -> io::Result<Vec<String>> {
    let accounts = read_accounts(data_dir)?;

    Ok(accounts.into_iter().map(|account| account.name).collect())
}

/// Checks whether the content of an accounts file has an account. `path` only goes into the error.
pub(crate) fn has_accounts(path: &Path, json: &str) -> io::Result<bool> {
    let accounts: Vec<Account> = private_file::parse(path, json.as_bytes())?;

    Ok(!accounts.is_empty())
}

fn read_accounts(data_dir: &Path) -> io::Result<Vec<Account>> {
    private_file::read(&data_dir.join(ACCOUNTS_FILE))
}

fn hash_password(password: &str) -> password_hash::Result<String> {
    // second recommended option of RFC 9106, section 4
    let params = Params::new(64 * 1024, 3, 4, None)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    Ok(argon2.hash_password(password.as_bytes())?.to_string())
}
