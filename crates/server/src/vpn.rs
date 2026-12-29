use std::{
    collections::HashMap,
    fs::DirBuilder,
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use crate::private_file;

/// Path of the WireGuard file in the data folder. Gluetun only reads the file with this name.
pub const VPN_FILE: &str = "wireguard/wg0.conf";

const REQUIRED_KEYS: [(&str, &str); 4] = [
    ("Interface", "PrivateKey"),
    ("Interface", "Address"),
    ("Peer", "PublicKey"),
    ("Peer", "Endpoint"),
];

pub(crate) struct VpnFile {
    path: PathBuf,
    writing: Mutex<()>,
}

impl VpnFile {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(VPN_FILE),
            writing: Mutex::new(()),
        }
    }

    pub(crate) fn exists(&self) -> io::Result<bool> {
        self.path.try_exists()
    }

    pub(crate) fn save(&self, content: &[u8]) -> io::Result<()> {
        // writes 1 file at a time because all writes use the same temporary file
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(dir) = self.path.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        private_file::save_bytes(&self.path, content)
    }
}

/// Finds the keys that Gluetun needs and the file doesn't have. All keys are missing in a file
/// that isn't UTF-8.
pub(crate) fn missing_keys(content: &[u8]) -> Vec<&'static str> {
    let text = str::from_utf8(content).unwrap_or_default();
    let values = read_values(text.strip_prefix('\u{feff}').unwrap_or(text));

    REQUIRED_KEYS
        .into_iter()
        .filter(|(section, key)| {
            values
                .get(&(section.to_lowercase(), key.to_lowercase()))
                .is_none_or(|value| value.is_empty())
        })
        .map(|(_, key)| key)
        .collect()
}

/// Reads the values by section and key in lowercase. Sections with the same name are merged and
/// the last value of a key counts, like in Gluetun's parser (<https://github.com/go-ini/ini>).
fn read_values(text: &str) -> HashMap<(String, String), &str> {
    let mut values = HashMap::new();
    let mut section = String::new();

    for line in text.lines().map(str::trim) {
        if let Some((name, _)) = line
            .strip_prefix('[')
            .and_then(|rest| rest.rsplit_once(']'))
        {
            section = name.to_lowercase();
        } else if let Some((key, value)) = line.split_once(['=', ':']) {
            // a commented out key doesn't need a check because its name starts with `#` or `;`
            let key = key.trim_end().to_lowercase();
            let value = value.split(['#', ';']).next().unwrap_or_default().trim();
            // Gluetun reads `""` as an empty value
            let value = value.trim_matches(['"', '\'']);
            values.insert((section.clone(), key), value);
        }
    }

    values
}

#[cfg(test)]
mod tests {
    mod wireguard_file;
}
