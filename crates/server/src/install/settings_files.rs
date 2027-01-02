use std::io;

use crate::{
    hex::random_hex,
    vpn::{ENV_FILE as VPN_ENV_FILE, KEY_VARIABLE},
};

pub(crate) const POSTGRES_ENV_FILE: &str = "postgres.env";
pub(crate) const JACKUI_ENV_FILE: &str = "jackui.env";
pub(crate) const JACKETT_KEY_FILE: &str = "jackett_api_key.txt";

pub(super) const PRIVATE_MODE: u32 = 0o600;
/// Lets Jackett read its key as another user.
const JACKETT_KEY_MODE: u32 = 0o644;

const DATABASE_PASSWORD: &str = "POSTGRES_PASSWORD";
const JACKUI_DATABASE_PASSWORD: &str = "JACKUI_PG_PASSWORD";
const JACKETT_KEY: &str = "JACKETT_API_KEY";

pub(super) struct SettingsFile {
    pub(super) name: &'static str,
    pub(super) mode: u32,
    pub(super) exists: bool,
    pub(super) text: String,
    pub(super) added: Vec<&'static str>,
    pub(super) replacement: Option<Replacement>,
    pub(super) removed: Option<&'static str>,
}

/// A value that was different in `jackui.env`.
pub(super) struct Replacement {
    pub(super) old: &'static str,
    /// Variable in `jackui.env`.
    pub(super) new: &'static str,
}

impl SettingsFile {
    fn read(
        name: &'static str,
        mode: u32,
        read: &mut impl FnMut(&'static str, u32) -> io::Result<Option<String>>,
    ) -> io::Result<Self> {
        Ok(Self::new(name, mode, read(name, mode)?))
    }

    pub(super) fn new(name: &'static str, mode: u32, text: Option<String>) -> Self {
        Self {
            name,
            mode,
            exists: text.is_some(),
            text: text.unwrap_or_default(),
            added: Vec::new(),
            replacement: None,
            removed: None,
        }
    }

    pub(super) fn is_changed(&self) -> bool {
        !self.added.is_empty() || self.replacement.is_some() || self.removed.is_some()
    }

    /// Returns the value of the last line with the variable because Podman and systemd also use
    /// that line.
    pub(super) fn value(&self, variable: &str) -> Option<&str> {
        self.text
            .lines()
            .rev()
            .find_map(|line| read_value(line, variable))
            .filter(|value| !value.trim().is_empty())
    }

    /// Adds the variable if it doesn't have a value. Returns its value.
    pub(super) fn complete(
        &mut self,
        variable: &'static str,
        create_value: impl FnOnce() -> io::Result<String>,
    ) -> io::Result<String> {
        if let Some(value) = self.value(variable) {
            return Ok(value.to_owned());
        }

        let value = create_value()?;
        self.append(variable, &value);
        self.added.push(variable);
        Ok(value)
    }

    /// Replaces all lines with the variable by a new line at the end.
    pub(super) fn set(&mut self, variable: &str, value: &str) {
        self.text = self
            .text
            .split_inclusive('\n')
            .filter(|line| read_value(line, variable).is_none())
            .collect();
        self.append(variable, value);
    }

    fn append(&mut self, variable: &str, value: &str) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.text.push_str(&format!("{variable}={value}\n"));
    }

    fn comment_out(&mut self, variable: &str) {
        self.text = self
            .text
            .split_inclusive('\n')
            .map(|line| match read_value(line, variable) {
                Some(_) => format!("# {line}"),
                None => line.to_owned(),
            })
            .collect();
    }
}

pub(super) struct SettingsFiles {
    vpn: SettingsFile,
    postgres: SettingsFile,
    jackui: SettingsFile,
    jackett_key: SettingsFile,
}

impl SettingsFiles {
    pub(super) fn read(
        mut read: impl FnMut(&'static str, u32) -> io::Result<Option<String>>,
    ) -> io::Result<Self> {
        Ok(Self {
            vpn: SettingsFile::read(VPN_ENV_FILE, PRIVATE_MODE, &mut read)?,
            postgres: SettingsFile::read(POSTGRES_ENV_FILE, PRIVATE_MODE, &mut read)?,
            jackui: SettingsFile::read(JACKUI_ENV_FILE, PRIVATE_MODE, &mut read)?,
            jackett_key: SettingsFile::read(JACKETT_KEY_FILE, JACKETT_KEY_MODE, &mut read)?,
        })
    }

    pub(super) fn all(&self) -> [&SettingsFile; 4] {
        [&self.vpn, &self.postgres, &self.jackui, &self.jackett_key]
    }

    /// Adds all missing passwords and keys.
    ///
    /// If 2 files have different values, the value in `jackui.env` replaces the other value. A server
    /// that works always has the right value in `jackui.env` because JackUI connects with it. The
    /// other files can be outdated because Postgres and Jackett only read them at the first start.
    pub(super) fn complete(&mut self) -> io::Result<()> {
        self.vpn.complete(KEY_VARIABLE, || {
            let key = random_hex()?;
            Ok(format!(r#"{{"auth":"apikey","apikey":"{key}"}}"#))
        })?;

        self.complete_database_password()?;
        self.jackui.complete("JACKUI_ADMIN_PASSWORD", random_hex)?;
        self.jackui.complete("JACKUI_JWT_SECRET", random_hex)?;
        self.complete_jackett_key()
    }

    fn complete_database_password(&mut self) -> io::Result<()> {
        let old_password = self.postgres.value(DATABASE_PASSWORD).map(str::to_owned);
        let password = self.jackui.complete(JACKUI_DATABASE_PASSWORD, || {
            old_password.clone().map_or_else(random_hex, Ok)
        })?;

        if old_password.is_some_and(|old_password| old_password != password) {
            // keeps the old password because an existing database can still use it
            self.postgres.comment_out(DATABASE_PASSWORD);
            self.postgres.append(DATABASE_PASSWORD, &password);
            self.postgres.replacement = Some(Replacement {
                old: DATABASE_PASSWORD,
                new: JACKUI_DATABASE_PASSWORD,
            });
        }
        self.postgres
            .complete(DATABASE_PASSWORD, || Ok(password))
            .map(drop)
    }

    fn complete_jackett_key(&mut self) -> io::Result<()> {
        let old_key = self.jackett_key.text.trim().lines().next();
        let key = self.jackui.complete(JACKETT_KEY, || {
            old_key.map_or_else(random_hex, |key| Ok(key.to_owned()))
        })?;

        // compares the whole file because Jackett would use a line break as part of the key
        if self.jackett_key.text != key {
            if old_key.is_none() {
                self.jackett_key.added.push("the key");
            } else if self.jackett_key.text.trim_end_matches(['\r', '\n']) == key {
                self.jackett_key.removed = Some("the line break after the key");
            } else if old_key == Some(key.as_str()) {
                self.jackett_key.removed = Some("everything except the key");
            } else {
                self.jackett_key.replacement = Some(Replacement {
                    old: "the key",
                    new: JACKETT_KEY,
                });
            }
            self.jackett_key.text = key;
        }

        Ok(())
    }
}

/// Removes the quotes around a value of an env file.
pub(super) fn remove_quotes(value: &str) -> &str {
    let value = value.trim();

    // only removes a pair of quotes because systemd reads the next line too if 1 is missing
    ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value)
}

fn read_value<'a>(line: &'a str, variable: &str) -> Option<&'a str> {
    let (name, value) = line.split_once('=')?;

    (name.trim_start() == variable).then_some(value)
}
