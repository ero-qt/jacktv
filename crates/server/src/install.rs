mod lock;
mod private_folder;
mod settings_files;
mod user;

use std::{
    io::{self, ErrorKind},
    path::Path,
};

use rustix::process::geteuid;

use crate::vpn::VPN_FILE;
use lock::lock;
use private_folder::{Outcome, PrivateFolder, check_hard_link_protection};
pub(crate) use settings_files::{JACKETT_KEY_FILE, JACKUI_ENV_FILE, POSTGRES_ENV_FILE};
use settings_files::{PRIVATE_MODE, SettingsFile, SettingsFiles};
use user::User;

/// File in a folder that only root can change.
const LOCK_FILE: &str = "/run/jacktv-install.lock";

const HARD_LINK_PROTECTION: &str = "/proc/sys/fs/protected_hardlinks";

type Print<'a> = &'a mut dyn FnMut(&str);

/// Creates the user `jacktv` and the data folder with all passwords and keys. Keeps everything that
/// exists already. Fails if another run hasn't ended yet.
pub fn install(data_dir: &Path, print: Print) -> io::Result<()> {
    if !geteuid().is_root() {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "'jacktv install' needs root, run it with 'sudo'",
        ));
    }

    let _lock = lock(Path::new(LOCK_FILE))?;

    check_hard_link_protection(Path::new(HARD_LINK_PROTECTION))?;

    let user = User::find_or_create(print)?;
    create_data_dir(data_dir, user, print)
}

fn create_data_dir(path: &Path, user: User, print: Print) -> io::Result<()> {
    let (data_dir, outcome) = PrivateFolder::create(path, user)?;
    print_outcome(outcome, path, print);

    let (wireguard_name, vpn_file_name) = VPN_FILE
        .split_once('/')
        .expect("the WireGuard file should be in a folder");
    let (wireguard_dir, outcome) = data_dir.create_folder(wireguard_name)?;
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

    print(&format!("All settings are in '{}'.", path.display()));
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
    mod files;
    mod planted_files;

    use std::{fs, os::unix::fs::MetadataExt, path::Path};

    use super::{create_data_dir, user::User};

    fn try_install(data_dir: &Path) -> Result<String, String> {
        // uses the user that runs the tests because only root can give files to another user
        let metadata = fs::metadata(data_dir.parent().unwrap()).unwrap();
        let user = User {
            id: metadata.uid(),
            group_id: metadata.gid(),
        };

        let mut output = String::new();
        create_data_dir(data_dir, user, &mut |line| {
            output.push_str(line);
            output.push('\n');
        })
        .map(|()| output)
        .map_err(|error| error.to_string())
    }
}
