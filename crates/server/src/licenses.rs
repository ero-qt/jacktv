use std::io::{self, ErrorKind, Write};

// is empty in other builds because only a release build gets the notices
const NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/license-notices.txt"));

/// Writes the licenses of all packages in this program as plain text.
pub fn write_license_notices(output: &mut impl Write) -> io::Result<()> {
    write_notices(NOTICES, output)
}

fn write_notices(notices: &str, output: &mut impl Write) -> io::Result<()> {
    if notices.is_empty() {
        return Err(io::Error::other(
            "this build of jacktv doesn't contain the license notices, only the released programs do",
        ));
    }

    match output
        .write_all(notices.as_bytes())
        .and_then(|()| output.flush())
    {
        // a pager or `head` can close the pipe before the end
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    mod write_notices;
}
