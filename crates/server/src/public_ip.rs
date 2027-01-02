use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    net::{Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Debug, PartialEq)]
pub enum PublicIpError {
    NotIpv4(String),
    Ipv6(Ipv6Addr),
    NotPublic(Ipv4Addr),
}

impl Display for PublicIpError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotIpv4(text) => write!(formatter, "'{text}' isn't an IPv4 address"),
            Self::Ipv6(address) => write!(
                formatter,
                "'{address}' is an IPv6 address, jacktv needs an IPv4 address"
            ),
            Self::NotPublic(address) => write!(formatter, "'{address}' isn't a public address"),
        }
    }
}

impl Error for PublicIpError {}

/// Reads an IPv4 address and checks that it's public.
pub fn parse_public_ip(text: &str) -> Result<Ipv4Addr, PublicIpError> {
    let text = text.trim();

    match text.parse() {
        Ok(address) if is_public(address) => Ok(address),
        Ok(address) => Err(PublicIpError::NotPublic(address)),
        Err(_) => Err(match text.parse() {
            Ok(address) => PublicIpError::Ipv6(address),
            Err(_) => PublicIpError::NotIpv4(text.to_owned()),
        }),
    }
}

/// Checks an address while someone types it. Only returns an error if more characters can't fix it.
pub(crate) fn check_unfinished_ip(text: &str) -> Result<(), PublicIpError> {
    match parse_public_ip(text) {
        Err(PublicIpError::NotIpv4(text)) if is_start_of_ipv4(&text) => Ok(()),
        result => result.map(drop),
    }
}

pub(crate) fn is_public(address: Ipv4Addr) -> bool {
    // private range of internet providers and VPNs like Tailscale (RFC 6598)
    let is_shared = matches!(address.octets(), [100, 64..=127, ..]);

    // 0.0.0.0/8, multicast and everything above it, which includes netmasks (RFC 6890)
    let is_reserved = matches!(address.octets(), [0 | 224.., ..]);

    !(address.is_private()
        || is_shared
        || is_reserved
        || address.is_loopback()
        || address.is_link_local())
}

fn is_start_of_ipv4(text: &str) -> bool {
    let last_number = if text.is_empty() || text.ends_with('.') {
        "0"
    } else {
        ""
    };
    let missing_numbers = ".0".repeat(3_usize.saturating_sub(text.matches('.').count()));

    format!("{text}{last_number}{missing_numbers}")
        .parse::<Ipv4Addr>()
        .is_ok()
}

#[cfg(test)]
mod tests {
    mod parse;
    mod unfinished;
}
