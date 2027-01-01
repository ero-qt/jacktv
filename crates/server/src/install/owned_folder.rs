use std::{
    fs::{self, File, Permissions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt, fchown},
    path::{Path, PathBuf},
};

use rustix::{
    fd::AsFd,
    fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, mkdirat, openat, renameat, statat, unlinkat},
    io::Errno,
};

use super::user::User;

const NOT_REGULAR: &str = "it isn't a regular file";

/// Fails if users can create hard links to files of other users.
///
/// The user `jacktv` could otherwise remove a hard link after root opens it, which hides it from the
/// link count that `OwnedFolder` checks.
pub(super) fn check_hard_link_protection(setting: &Path) -> io::Result<()> {
    let value = fs::read_to_string(setting).map_err(|error| add_path("read", setting, &error))?;
    if value.trim() != "1" {
        return Err(io::Error::other(
            "'jacktv install' needs 'fs.protected_hardlinks' to be 1, set it with \
             'sudo sysctl fs.protected_hardlinks=1'",
        ));
    }

    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Outcome {
    Created,
    AccessChanged,
    Unchanged,
}

/// A folder that belongs to `user`.
///
/// The user can replace everything in the folder while root works in it. All files are opened
/// through `handle` and without following symlinks because root could otherwise change files
/// outside of the folder.
pub(super) struct OwnedFolder {
    path: PathBuf,
    handle: File,
    user: User,
}

impl OwnedFolder {
    /// Creates a folder whose parent only root can change. The folder can be a symlink.
    pub(super) fn create(path: &Path, user: User, mode: u32) -> io::Result<(Self, Outcome)> {
        Self::create_at(CWD, path, path.to_owned(), OFlags::empty(), user, mode)
    }

    /// Opens a folder without changing its owner and mode. Returns `None` if the folder doesn't exist.
    pub(super) fn find(path: &Path, user: User) -> io::Result<Option<Self>> {
        match Self::open_at(CWD, path, path.to_owned(), OFlags::empty(), user) {
            Ok(folder) => Ok(Some(folder)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn create_folder(&self, name: &str, mode: u32) -> io::Result<(Self, Outcome)> {
        Self::create_at(
            &self.handle,
            Path::new(name),
            self.path.join(name),
            OFlags::NOFOLLOW,
            self.user,
            mode,
        )
    }

    fn create_at(
        parent: impl AsFd,
        name: &Path,
        path: PathBuf,
        flags: OFlags,
        user: User,
        mode: u32,
    ) -> io::Result<(Self, Outcome)> {
        let is_new = match mkdirat(&parent, name, Mode::from_raw_mode(mode)) {
            Ok(()) => true,
            Err(Errno::EXIST) => false,
            Err(error) => return Err(add_path("create", &path, &error.into())),
        };

        let folder = Self::open_at(parent, name, path, flags, user)?;
        let access = set_access(&folder.handle, &folder.path, user, mode)?;
        let outcome = if is_new { Outcome::Created } else { access };
        Ok((folder, outcome))
    }

    fn open_at(
        parent: impl AsFd,
        name: &Path,
        path: PathBuf,
        flags: OFlags,
        user: User,
    ) -> io::Result<Self> {
        let open_flags = flags | OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let handle = match openat(&parent, name, open_flags, Mode::empty()) {
            Ok(handle) => File::from(handle),
            Err(error) => {
                // looks at the file type because Linux returns `NOTDIR` for a symlink too
                let is_symlink = flags.contains(OFlags::NOFOLLOW)
                    && statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)
                        .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode).is_symlink());
                let error = match error {
                    Errno::NOTDIR if is_symlink => io::Error::other("it's a symlink"),
                    Errno::NOTDIR => io::Error::other("it isn't a folder"),
                    error => error.into(),
                };
                return Err(add_path("open", &path, &error));
            }
        };

        Ok(Self { path, handle, user })
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Gives a file to the user if the file exists.
    pub(super) fn correct_access(&self, name: &str, mode: u32) -> io::Result<Outcome> {
        match self.open(name)? {
            Some(file) => set_access(&file, &self.path(name), self.user, mode),
            None => Ok(Outcome::Unchanged),
        }
    }

    /// Reads a file. Returns `None` if the file doesn't exist.
    pub(super) fn read(&self, name: &str) -> io::Result<Option<String>> {
        self.read_bytes(name)?
            .map(String::from_utf8)
            .transpose()
            .map_err(|error| {
                let error = io::Error::new(ErrorKind::InvalidData, error.utf8_error());
                add_path("read", &self.path(name), &error)
            })
    }

    /// Reads a file that can have any content. Returns `None` if the file doesn't exist.
    pub(super) fn read_bytes(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let Some(mut file) = self.open(name)? else {
            return Ok(None);
        };

        let mut content = Vec::new();
        file.read_to_end(&mut content)
            .map_err(|error| add_path("read", &self.path(name), &error))?;
        Ok(Some(content))
    }

    /// Replaces a file in 1 step.
    pub(super) fn write(&self, name: &str, text: &str, mode: u32) -> io::Result<()> {
        let temporary_name = temporary_name(name);
        let temporary_path = self.path(&temporary_name);
        // removes the file that an interrupted run leaves behind
        match unlinkat(&self.handle, &temporary_name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(error) => return Err(add_path("remove", &temporary_path, &error.into())),
        }

        // `EXCL` also fails for a symlink
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let private = Mode::from_raw_mode(0o600);
        let mut file = openat(&self.handle, &temporary_name, flags, private)
            .map(File::from)
            .map_err(|error| add_path("create", &temporary_path, &error.into()))?;
        file.write_all(text.as_bytes())
            .map_err(|error| add_path("write", &temporary_path, &error))?;
        set_access(&file, &temporary_path, self.user, mode)?;
        file.sync_all()
            .map_err(|error| add_path("write", &temporary_path, &error))?;

        renameat(&self.handle, &temporary_name, &self.handle, name)
            .map_err(|error| add_path("write", &self.path(name), &error.into()))
    }

    /// Removes all files in the folder. Keeps the folders in it.
    pub(super) fn remove_files(&self) -> io::Result<()> {
        let entries = Dir::read_from(&self.handle)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(|error| add_path("read", &self.path, &error.into()))?;

        for entry in entries {
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            match unlinkat(&self.handle, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::ISDIR) => {}
                Err(error) => {
                    let path = self.path(&name.to_string_lossy());
                    return Err(add_path("remove", &path, &error.into()));
                }
            }
        }

        Ok(())
    }

    fn open(&self, name: &str) -> io::Result<Option<File>> {
        self.open_regular_file(name)
            .map_err(|error| add_path("open", &self.path(name), &error))
    }

    fn open_regular_file(&self, name: &str) -> io::Result<Option<File>> {
        // `NONBLOCK` opens a FIFO at once because root would otherwise wait until a program writes
        // to it
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = match openat(&self.handle, name, flags, Mode::empty()) {
            Ok(handle) => File::from(handle),
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP) => return Err(io::Error::other("it's a symlink")),
            // Linux returns `NXIO` for a socket
            Err(Errno::NXIO) => return Err(io::Error::other(NOT_REGULAR)),
            Err(error) => return Err(error.into()),
        };

        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::other(NOT_REGULAR));
        }
        // a hard link can be another name of a file outside of the folder
        if metadata.nlink() > 1 {
            return Err(io::Error::other("the file has more than 1 hard link"));
        }

        Ok(Some(file))
    }
}

/// Returns the name of the file that `write` renames to `name`.
pub(super) fn temporary_name(name: &str) -> String {
    format!(".{name}.jacktv-install")
}

fn set_access(file: &File, path: &Path, user: User, mode: u32) -> io::Result<Outcome> {
    let metadata = file
        .metadata()
        .map_err(|error| add_path("read the owner and mode of", path, &error))?;
    let access = (metadata.uid(), metadata.gid(), metadata.mode() & 0o7777);
    if access == (user.id, user.group_id, mode) {
        return Ok(Outcome::Unchanged);
    }

    fchown(file, Some(user.id), Some(user.group_id))
        .map_err(|error| add_path("change the owner of", path, &error))?;
    file.set_permissions(Permissions::from_mode(mode))
        .map_err(|error| add_path("change the mode of", path, &error))?;
    Ok(Outcome::AccessChanged)
}

pub(super) fn add_path(action: &str, path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("can't {action} '{}': {error}", path.display()),
    )
}
