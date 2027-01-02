use std::{
    io,
    process::{Command, Output},
};

pub(super) fn run(program: &str, arguments: &[&str]) -> io::Result<Output> {
    Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| start_error(program, &error))
}

/// Runs a program and returns its output. Fails if the exit code isn't 0.
pub(super) fn run_ok(program: &str, arguments: &[&str]) -> io::Result<String> {
    let output = run(program, arguments)?;
    if !output.status.success() {
        return Err(command_error(program, &output));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn start_error(program: &str, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("can't run '{program}': {error}"))
}

pub(super) fn command_error(program: &str, output: &Output) -> io::Error {
    io::Error::other(format!(
        "'{program}' failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim_end()
    ))
}
