use std::io;

use sha2::{Digest, Sha256};

pub(crate) fn sha256_hex(content: impl AsRef<[u8]>) -> String {
    to_hex(&Sha256::digest(content))
}

/// Returns 256 random bits from the operating system.
pub(crate) fn random_hex() -> io::Result<String> {
    let mut random = [0; 32];
    getrandom::fill(&mut random)?;

    Ok(to_hex(&random))
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    mod sha256;
}
