use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use rustix::fs::OFlags;

use super::private_folder::add_path;

/// Keeps other runs of `jacktv install` out until the returned file is closed. Fails if another run
/// has the lock.
///
/// Linux also removes the lock when the program is killed. Programs that `jacktv` starts don't keep
/// the lock because the standard library closes the file for them.
pub(super) fn lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(OFlags::NOFOLLOW.bits().cast_signed())
        .open(path)
        .map_err(|error| add_path("open", path, &error))?;

    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err(io::Error::other("'jacktv install' is already running"))
        }
        Err(TryLockError::Error(error)) => Err(add_path("lock", path, &error)),
    }
}

#[cfg(test)]
mod tests {
    mod second_lock;
    mod symlink;
}
