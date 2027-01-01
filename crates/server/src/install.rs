mod apt;
mod cache_limit;
mod command;
mod ctrl_c;
mod deploy_files;
mod lock;
mod owned_folder;
mod requirements;
mod server_address;
mod server_domain;
mod settings_files;
mod setup_link;
mod setup_page;
mod terminal;
mod units;
mod user;

use std::{
    io::{self, ErrorKind, IsTerminal},
    net::Ipv4Addr,
    path::Path,
    time::SystemTime,
};

use rustix::process::geteuid;

use crate::{domain::Domain, vpn::VPN_FILE};
pub(crate) use cache_limit::CACHE_LIMIT;
use cache_limit::{find_free_volume_bytes, limit_cache};
use ctrl_c::run_until_ctrl_c;
use lock::lock;
use owned_folder::{Outcome, OwnedFolder, check_hard_link_protection};
use requirements::meet_requirements;
use server_address::{find_server_address, read_address};
use server_domain::{check_dns, find_domain};
pub(crate) use settings_files::{JACKETT_KEY_FILE, JACKUI_ENV_FILE, POSTGRES_ENV_FILE};
use settings_files::{PRIVATE_MODE, SettingsFile, SettingsFiles, remove_quotes};
use setup_link::create_first_link;
use setup_page::{Answer, SetupPage};
use units::{
    CADDY, is_caddy_outdated, load_units, pull_missing_images, remove_unused_images, restart,
    start_jacktv, stop_outdated_apps,
};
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
    /// Someone pressed Ctrl+C or Esc before the first change.
    Canceled,
    /// Someone pressed Ctrl+C after the first change.
    Interrupted,
    Failed(io::Error),
}

impl From<io::Error> for InstallError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

/// Installs or updates `jacktv` and prints a one-time link for the first account.
///
/// Fails if another run hasn't ended yet. Offers to install missing packages with apt before
/// everything else.
///
/// Saves the server's public address and its domain and creates the user `jacktv` and the data
/// folder with all passwords and keys. Keeps all settings that exist already. Asks for the address
/// if it can't find the address itself and waits until the domain resolves to the address.
///
/// Then pulls the images, limits JackUI's cache, writes and starts the units and waits until the
/// setup page answers with a valid certificate. Only restarts units that run with old files and
/// removes the images that they don't use anymore.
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

    let has_new_packages = meet_requirements()?;
    match install_jacktv(data_dir, env_dir, public_ip, domain, print) {
        // returns `Interrupted` because the new packages stay installed
        Err(InstallError::Canceled) if has_new_packages => Err(InstallError::Interrupted),
        result => result,
    }
}

fn install_jacktv(
    data_dir: &Path,
    env_dir: &Path,
    public_ip: Option<Ipv4Addr>,
    domain: Option<Domain>,
    print: Print,
) -> Result<(), InstallError> {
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
    let data_dir = create_data_dir(data_dir, user, print)?;

    let page = match domain {
        Some(domain) => SetupPage::new(domain),
        None => SetupPage::new(public_ip),
    };
    run_until_ctrl_c(install_units(
        &env_dir.join(ENV_FILE),
        &data_dir,
        public_ip,
        &page,
        print,
    ))?
    .ok_or(InstallError::Interrupted)??;

    print_link(&data_dir, &page, print)?;
    Ok(())
}

async fn install_units(
    env_file: &Path,
    data_dir: &OwnedFolder,
    public_ip: Ipv4Addr,
    page: &SetupPage,
    print: Print<'_>,
) -> io::Result<()> {
    // pulls the images before it writes the units because the old units keep working if this fails
    pull_missing_images().await?;
    // reads the free space after the pull because the images can be on the same disk as the cache
    limit_cache(data_dir, find_free_volume_bytes, print)?;
    let replaced_images = deploy_files::write_all(print)?;
    load_units()?;

    let caddy_start = SystemTime::now();
    // also restarts Caddy if the page is down because Caddy can wait for hours before it requests a
    // certificate again
    let is_page_down = matches!(page.request().await?, Answer::None(_));
    // restarts Caddy before `stop_outdated_apps` because everything else keeps running if this fails
    if is_page_down || is_caddy_outdated(env_file)? {
        restart(CADDY, print)?;
    }
    stop_outdated_apps(&data_dir.path(JACKUI_ENV_FILE), print)?;
    start_jacktv(public_ip, print)?;

    page.wait(caddy_start, print).await?;
    remove_unused_images(&replaced_images, print);
    Ok(())
}

/// Prints a link that creates the first account, or the address of the page if there is an account.
fn print_link(data_dir: &OwnedFolder, page: &SetupPage, print: Print) -> io::Result<()> {
    // only shows the link in a terminal because everything else could save it
    if !io::stdout().is_terminal() {
        print(&format!(
            "Setup page: {}\n\nRun 'sudo jacktv install' in a terminal if you need a link to create \
             your account.",
            page.url
        ));
        return Ok(());
    }

    match create_first_link(data_dir)? {
        Some(code) => print(&format!(
            "\nOpen this link to create your account:\n\n{}/#{code}",
            page.url
        )),
        None => print(&format!("Setup page: {}", page.url)),
    }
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

    Ok(())
}

fn create_data_dir(path: &Path, user: User, print: Print) -> io::Result<OwnedFolder> {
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
    Ok(data_dir)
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
    mod cache_limit;
    mod env_file;
    mod files;
    mod first_link;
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
        .map(|_| output)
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
