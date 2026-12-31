use std::{
    io,
    process::{Command, Output},
};

use super::Print;

const NAME: &str = "jacktv";
/// Exit code of `getent` for a name that doesn't exist.
const NOT_FOUND: i32 = 2;

#[derive(Clone, Copy)]
pub(super) struct User {
    pub(super) id: u32,
    pub(super) group_id: u32,
}

impl User {
    pub(super) const ROOT: Self = Self { id: 0, group_id: 0 };

    pub(super) fn find_or_create(print: Print) -> io::Result<Self> {
        if let Some(user) = Self::find()? {
            return Ok(user);
        }

        // uses the full path because `su` without `-` leaves `/usr/sbin` out of `PATH`
        let useradd = run("/usr/sbin/useradd", &["--system", NAME])?;
        if !useradd.status.success() {
            return Err(command_error("/usr/sbin/useradd", &useradd));
        }
        print(&format!("Created the user '{NAME}'."));

        Self::find()?.ok_or_else(|| io::Error::other(format!("can't find the new user '{NAME}'")))
    }

    fn find() -> io::Result<Option<Self>> {
        let getent = run("/usr/bin/getent", &["passwd", NAME])?;
        if getent.status.code() == Some(NOT_FOUND) {
            return Ok(None);
        }
        if !getent.status.success() {
            return Err(command_error("/usr/bin/getent", &getent));
        }

        let entry = String::from_utf8_lossy(&getent.stdout);
        let mut ids = entry.split(':').skip(2).map(str::parse);
        match (ids.next(), ids.next()) {
            (Some(Ok(id)), Some(Ok(group_id))) => Ok(Some(Self { id, group_id })),
            _ => Err(io::Error::other(format!(
                "can't read the IDs of the user '{NAME}' from '{}'",
                entry.trim_end()
            ))),
        }
    }
}

fn run(program: &str, arguments: &[&str]) -> io::Result<Output> {
    Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| io::Error::new(error.kind(), format!("can't run '{program}': {error}")))
}

fn command_error(program: &str, output: &Output) -> io::Error {
    io::Error::other(format!(
        "'{program}' failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim_end()
    ))
}
