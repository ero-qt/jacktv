mod gluetun;
mod vpn_status;
mod vpn_test;
mod vpn_watch;

use std::{
    collections::HashMap,
    fs::{self, DirBuilder},
    io,
    net::IpAddr,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};

use crate::{hex::sha256_hex, private_file};
pub(crate) use gluetun::{ENV_FILE, KEY_VARIABLE, TunnelStatus};
pub(crate) use vpn_status::{Action, Failure, StepName, VpnStatus};
pub(crate) use vpn_test::VPN_UNIT;

/// Path of the WireGuard file in the data folder, as the admin sent it.
pub const VPN_FILE: &str = "wireguard/wg0.conf";

/// Path of the WireGuard file for Gluetun in the data folder. `WIREGUARD_CONF_SECRETFILE` in
/// `jacktv-vpn.container` has its path in the container.
pub const GLUETUN_FILE: &str = "wireguard/gluetun.conf";

/// Path of the JSON file in the data folder with the name of the uploaded WireGuard file. It isn't
/// in `wireguard` because Gluetun's container has that folder.
pub const VPN_NAME_FILE: &str = "vpn_file.json";

/// Longest name of a file on Linux in bytes.
const MAX_NAME_LENGTH: usize = 255;

const REQUIRED_KEYS: [(&str, &str); 4] = [
    ("Interface", "PrivateKey"),
    ("Interface", "Address"),
    ("Peer", "PublicKey"),
    ("Peer", "Endpoint"),
];

/// Name of an uploaded WireGuard file.
#[derive(Default, Deserialize, Serialize)]
struct UploadedName {
    name: Option<String>,
    /// SHA-256 of the content that was uploaded with the name.
    sha256: String,
}

pub(crate) struct VpnFile {
    path: PathBuf,
    name_path: PathBuf,
    writing: Mutex<()>,
}

impl VpnFile {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(VPN_FILE),
            name_path: data_dir.join(VPN_NAME_FILE),
            writing: Mutex::new(()),
        }
    }

    /// Replaces the file and its name. Saves the file without a name if `name` isn't valid. If the
    /// name can't be saved, the error only goes to the log because the VPN runs without the name.
    pub(crate) fn save(&self, content: &[u8], name: Option<String>) -> io::Result<()> {
        // writes 1 file at a time because all writes use the same temporary file
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(dir) = self.path.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        private_file::save_bytes(&self.path, content)?;

        let uploaded_name = UploadedName {
            name: name.filter(|name| is_valid_name(name)),
            sha256: sha256_hex(content),
        };
        if let Err(error) = private_file::save(&self.name_path, &uploaded_name) {
            eprintln!("can't write '{}': {error}", self.name_path.display());
        }
        Ok(())
    }

    /// Returns the name that the file had when an admin uploaded it. Returns `None` if the file was
    /// replaced by hand since then.
    pub(crate) fn uploaded_name(&self) -> Option<String> {
        let UploadedName { name, sha256 } = private_file::read(&self.name_path).ok()?;
        let name = name?;
        let content = fs::read(&self.path).ok()?;

        (sha256_hex(content) == sha256).then_some(name)
    }
}

/// Returns whether the page can show the name of an uploaded file as it is.
fn is_valid_name(name: &str) -> bool {
    // these characters change the direction of text, which can hide the real end of a name
    // (<https://www.unicode.org/reports/tr9/#Directional_Formatting_Characters>)
    let changes_direction =
        |character| matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');

    !name.trim().is_empty()
        && name.len() <= MAX_NAME_LENGTH
        && !name.contains(|character: char| character.is_control() || changes_direction(character))
}

/// Finds the keys that Gluetun needs and the file doesn't have. All keys are missing in a file
/// that isn't UTF-8.
pub(crate) fn missing_keys(content: &[u8]) -> Vec<&'static str> {
    let values = read_values(content);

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

/// Returns the VPN server's name or address from `Endpoint` and the rest of the value, like
/// `:51820`.
fn read_server(content: &[u8]) -> Option<(String, String)> {
    let values = read_values(content);
    let endpoint = *values.get(&("peer".to_owned(), "endpoint".to_owned()))?;
    if endpoint.parse::<IpAddr>().is_ok() {
        return Some((endpoint.to_owned(), String::new()));
    }

    let (host, port) = endpoint.split_at(endpoint.rfind(':').unwrap_or(endpoint.len()));
    let address = host.trim_start_matches('[').trim_end_matches(']');
    let server = if address.parse::<IpAddr>().is_ok() {
        address
    } else {
        host
    };

    Some((server.to_owned(), port.to_owned()))
}

/// Reads the values by section and key in lowercase. Sections with the same name are merged and
/// the last value of a key counts, like in Gluetun's parser (<https://github.com/go-ini/ini>).
fn read_values(content: &[u8]) -> HashMap<(String, String), &str> {
    let text = str::from_utf8(content).unwrap_or_default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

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
    mod valid_name;
    mod wireguard_file;
}
