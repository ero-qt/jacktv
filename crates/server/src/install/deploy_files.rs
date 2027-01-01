use std::{
    io,
    path::{Path, PathBuf},
};

use rust_embed::Embed;

use super::{
    Print,
    owned_folder::{Outcome, OwnedFolder},
    print_outcome,
    user::User,
};

const FOLDER_MODE: u32 = 0o755;
const FILE_MODE: u32 = 0o644;

/// The units and the files that belong to them.
#[derive(Embed)]
#[folder = "../../deploy/"]
struct DeployFiles;

/// Returns the path that a file of `deploy/` has on the server.
pub(super) fn installed_path(name: &str) -> PathBuf {
    let folder = match name.rsplit_once('.') {
        Some((_, "conf")) => "/etc/tmpfiles.d",
        Some((_, "rules")) => "/etc/polkit-1/rules.d",
        Some((_, "service")) => "/etc/systemd/system",
        _ => "/etc/containers/systemd",
    };

    Path::new(folder).join(name)
}

/// Returns the images of all units.
pub(super) fn list_images() -> io::Result<Vec<String>> {
    let mut images = Vec::new();
    for name in DeployFiles::iter() {
        images.extend(find_images(&read(&name)?));
    }

    Ok(images)
}

/// Returns the images in the text of 1 or more units.
pub(super) fn find_images(text: &str) -> impl Iterator<Item = String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("Image="))
        .map(|image| image.trim_end().to_owned())
}

/// Writes all files that are missing or different on the server. Returns the images in the files
/// that it has replaced.
pub(super) fn write_all(print: Print) -> io::Result<Vec<String>> {
    let mut replaced_images = Vec::new();
    for name in DeployFiles::iter() {
        let path = installed_path(&name);
        let folder = open_folder(path.parent().unwrap_or(Path::new("/")), print)?;

        let outcome = folder.correct_access(&name, FILE_MODE)?;
        print_outcome(outcome, &path, print);

        let text = read(&name)?;
        let installed_content = folder.read_bytes(&name)?;
        if installed_content.as_deref() == Some(text.as_bytes()) {
            continue;
        }

        folder.write(&name, &text, FILE_MODE)?;
        if let Some(content) = installed_content {
            replaced_images.extend(find_images(&String::from_utf8_lossy(&content)));
            print(&format!("Replaced '{}'.", path.display()));
        } else {
            print_outcome(Outcome::Created, &path, print);
        }
    }

    Ok(replaced_images)
}

/// Opens a folder of the system. Doesn't change the owner and mode of a folder that exists because
/// the folder can belong to polkit.
fn open_folder(path: &Path, print: Print) -> io::Result<OwnedFolder> {
    if let Some(folder) = OwnedFolder::find(path, User::ROOT)? {
        return Ok(folder);
    }

    let (folder, outcome) = OwnedFolder::create(path, User::ROOT, FOLDER_MODE)?;
    print_outcome(outcome, path, print);
    Ok(folder)
}

fn read(name: &str) -> io::Result<String> {
    let file = DeployFiles::get(name)
        .ok_or_else(|| io::Error::other(format!("can't find 'deploy/{name}'")))?;

    String::from_utf8(file.data.into_owned()).map_err(io::Error::other)
}
