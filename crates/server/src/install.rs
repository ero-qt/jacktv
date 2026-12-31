mod lock;
mod owned_folder;
mod server_address;
mod server_domain;
mod settings_files;
mod terminal;
mod user;

use std::{
    io::{self, ErrorKind},
    net::Ipv4Addr,
    path::Path,
};

use rustix::process::geteuid;

use crate::{domain::Domain, vpn::VPN_FILE};
use lock::lock;
use owned_folder::{Outcome, OwnedFolder, check_hard_link_protection};
use server_address::{find_server_address, read_address};
use server_domain::{check_dns, find_domain};
pub(crate) use settings_files::{JACKETT_KEY_FILE, JACKUI_ENV_FILE, POSTGRES_ENV_FILE};
use settings_files::{PRIVATE_MODE, SettingsFile, SettingsFiles, remove_quotes};
use user::User;

const PRIVATE_FOLDER_MODE: u32 = 0o700;
const ENV_FOLDER_MODE: u32 = 0o755;
const ENV_FILE_MODE: u32 = 0o644;

/// File that `jacktv` and Caddy read the server's address from. Caddy also reads the domain.
const ENV_FILE: &str = "env";
const PUBLIC_IP: &str = "JACKTV_PUBLIC_IP";
const DOMAIN: &str = "JACKTV_DOMAIN";

/// File in a folder that only root can change.
const LOCK_FILE: &str = "/run/jacktv-install.lock";

const HARD_LINK_PROTECTION: &str = "/proc/sys/fs/protected_hardlinks";

type Print<'a> = &'a mut dyn FnMut(&str);

pub enum InstallError {
    /// Someone pressed Ctrl+C or Esc at a question.
    Canceled,
    Failed(io::Error),
}

impl From<io::Error> for InstallError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

/// Saves the server's public address and its domain and creates the user `jacktv` and the data
/// folder with all passwords and keys. Keeps everything that exists already.
///
/// Asks for the address if it can't find the address itself. Waits until the domain resolves to the
/// address.
///
/// Fails if another run hasn't ended yet.
pub fn install(
    data_dir: &Path,
    env_dir: &Path,
    public_ip: Option<Ipv4Addr>,
    domain: Option<Domain>,
    print: Print,
) -> Result<(), InstallError> {
    if !geteuid().is_root() {
        let message = "'jacktv install' needs root, run it with 'sudo'";
        return Err(io::Error::new(ErrorKind::PermissionDenied, message).into());
    }

    let _lock = lock(Path::new(LOCK_FILE))?;

    check_hard_link_protection(Path::new(HARD_LINK_PROTECTION))?;

    let env_file = read_env_file(env_dir)?;
    let saved_ip = env_file.value(PUBLIC_IP);
    let is_first_run = saved_ip.and_then(read_address).is_none();

    // asks and waits before the first change because both can be canceled
    let public_ip = find_server_address(public_ip, saved_ip)?;
    let record = find_domain(domain, env_file.value(DOMAIN), is_first_run, print)?;
    let domain = record.as_ref().map(|record| &record.domain);
    let changes = find_changes(&env_file, public_ip, domain);
    if let Some(record) = &record
        && !changes.is_empty()
    {
        check_dns(record, public_ip, print)?;
    }

    save_changes(env_dir, env_file, &changes, User::ROOT, print)?;
    let user = User::find_or_create(print)?;
    create_data_dir(data_dir, user, print)?;
    Ok(())
}

fn read_env_file(env_dir: &Path) -> io::Result<SettingsFile> {
    let text = match OwnedFolder::find(env_dir, User::ROOT)? {
        Some(folder) => folder.read(ENV_FILE)?,
        None => None,
    };
    Ok(SettingsFile::new(ENV_FILE, ENV_FILE_MODE, text))
}

/// Returns the variables that are different in the env file with their new values.
fn find_changes(
    file: &SettingsFile,
    public_ip: Ipv4Addr,
    domain: Option<&Domain>,
) -> Vec<(&'static str, String)> {
    let mut changes = Vec::new();
    if file.value(PUBLIC_IP).and_then(read_address) != Some(public_ip) {
        changes.push((PUBLIC_IP, public_ip.to_string()));
    }
    if let Some(domain) = domain
        && file.value(DOMAIN).map(remove_quotes) != Some(domain.as_str())
    {
        changes.push((DOMAIN, domain.to_string()));
    }

    changes
}

fn save_changes(
    env_dir: &Path,
    mut file: SettingsFile,
    changes: &[(&str, String)],
    user: User,
    print: Print,
) -> io::Result<()> {
    let (folder, outcome) = OwnedFolder::create(env_dir, user, ENV_FOLDER_MODE)?;
    print_outcome(outcome, env_dir, print);
    let path = folder.path(ENV_FILE);
    let outcome = folder.correct_access(ENV_FILE, ENV_FILE_MODE)?;
    print_outcome(outcome, &path, print);

    if changes.is_empty() {
        return Ok(());
    }

    for (variable, value) in changes {
        file.set(variable, value);
    }
    folder.write(ENV_FILE, &file.text, ENV_FILE_MODE)?;
    for (variable, value) in changes {
        print(&format!(
            "Set {variable} to {value} in '{}'.",
            path.display()
        ));
    }
    // the units can only run if the file existed before
    if file.exists {
        let is_new_address = changes.iter().any(|(variable, _)| *variable == PUBLIC_IP);
        print(if is_new_address {
            "Restart 'jacktv-caddy' and 'jacktv' because they only read the address when they \
             start."
        } else {
            "Restart 'jacktv-caddy' because it only reads the domain when it starts."
        });
    }

    Ok(())
}

fn create_data_dir(path: &Path, user: User, print: Print) -> io::Result<()> {
    let (data_dir, outcome) = OwnedFolder::create(path, user, PRIVATE_FOLDER_MODE)?;
    print_outcome(outcome, path, print);

    let (wireguard_name, vpn_file_name) = VPN_FILE
        .split_once('/')
        .expect("the WireGuard file should be in a folder");
    let (wireguard_dir, outcome) = data_dir.create_folder(wireguard_name, PRIVATE_FOLDER_MODE)?;
    print_outcome(outcome, &data_dir.path(wireguard_name), print);
    let outcome = wireguard_dir.correct_access(vpn_file_name, PRIVATE_MODE)?;
    print_outcome(outcome, &data_dir.path(VPN_FILE), print);

    // reads all files before it writes one because 2 files can share a value
    let mut files = SettingsFiles::read(|name, mode| {
        let outcome = data_dir.correct_access(name, mode)?;
        print_outcome(outcome, &data_dir.path(name), print);
        data_dir.read(name)
    })?;
    files.complete()?;

    for file in files.all() {
        if file.is_changed() {
            data_dir.write(file.name, &file.text, file.mode)?;
            print_change(file, &data_dir.path(file.name), print);
        }
    }

    print(&format!(
        "All passwords and keys are in '{}'.",
        path.display()
    ));
    Ok(())
}

fn print_outcome(outcome: Outcome, path: &Path, print: Print) {
    let path = path.display();

    match outcome {
        Outcome::Created => print(&format!("Created '{path}'.")),
        Outcome::AccessChanged => print(&format!("Corrected the owner and mode of '{path}'.")),
        Outcome::Unchanged => {}
    }
}

fn print_change(file: &SettingsFile, path: &Path, print: Print) {
    let path = path.display();

    if !file.exists {
        print(&format!("Created '{path}'."));
        return;
    }
    if !file.added.is_empty() {
        print(&format!("Added {} to '{path}'.", file.added.join(", ")));
    }
    if let Some(replacement) = &file.replacement {
        print(&format!(
            "Replaced {} in '{path}' with the value of {} because JackUI uses that one.",
            replacement.old, replacement.new
        ));
    }
    if let Some(removed) = file.removed {
        print(&format!("Removed {removed} from '{path}'."));
    }
}

#[cfg(test)]
mod tests {
    mod env_file;
    mod files;
    mod planted_files;

    use std::{fs, os::unix::fs::MetadataExt, path::Path};

    use super::{create_data_dir, user::User};

    fn try_install(data_dir: &Path) -> Result<String, String> {
        // uses the user that runs the tests because only root can give files to another user
        let user = owner(data_dir.parent().unwrap());

        let mut output = String::new();
        create_data_dir(data_dir, user, &mut |line| {
            output.push_str(line);
            output.push('\n');
        })
        .map(|()| output)
        .map_err(|error| error.to_string())
    }

    fn owner(path: &Path) -> User {
        let metadata = fs::metadata(path).unwrap();

        User {
            id: metadata.uid(),
            group_id: metadata.gid(),
        }
    }
}
