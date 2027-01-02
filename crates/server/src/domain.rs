use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    net::Ipv4Addr,
};

/// Subdomain that stands for the domain itself, like in the DNS settings of most providers.
pub(crate) const NO_SUBDOMAIN: &str = "@";

/// Full host name in lowercase, like `jacktv.example.com`.
#[derive(Clone, Debug, PartialEq)]
pub struct Domain(String);

#[derive(Clone, Debug, PartialEq)]
pub enum DomainError {
    Address(Ipv4Addr),
    NotAscii(String),
    NotDomain(String),
}

impl Domain {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Puts the subdomain in front of the domain. `@` returns the domain itself.
    pub(crate) fn with_subdomain(&self, subdomain: &str) -> Result<Self, DomainError> {
        match subdomain.trim() {
            NO_SUBDOMAIN => Ok(self.clone()),
            subdomain => check_host_name(format!("{}.{self}", subdomain.to_ascii_lowercase())),
        }
    }
}

impl Display for Domain {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Display for DomainError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(address) => {
                write!(formatter, "'{address}' is an IP address, not a domain")
            }
            Self::NotAscii(name) => write!(
                formatter,
                "'{name}' has non-ASCII characters, enter its 'xn--' form"
            ),
            Self::NotDomain(name) => {
                write!(formatter, "'{name}' isn't a domain like 'example.com'")
            }
        }
    }
}

impl Error for DomainError {}

/// Reads a domain. Also accepts a URL and only uses the domain from it.
pub fn parse_domain(text: &str) -> Result<Domain, DomainError> {
    let text = text.trim().to_ascii_lowercase();
    let without_scheme = ["https://", "http://"]
        .into_iter()
        .find_map(|scheme| text.strip_prefix(scheme))
        .unwrap_or(&text);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let name = match host.split_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    // a name can end with the dot of the DNS root
    let name = name.strip_suffix('.').unwrap_or(name);

    check_host_name(name.to_owned())
}

fn check_host_name(name: String) -> Result<Domain, DomainError> {
    if !name.is_ascii() {
        return Err(DomainError::NotAscii(name));
    }
    if let Ok(address) = name.parse() {
        return Err(DomainError::Address(address));
    }

    let (parents, last_label) = name.rsplit_once('.').unwrap_or_default();
    let is_domain = name.len() <= 253
        && parents.split('.').all(is_label)
        && is_label(last_label)
        // a number at the end would make it an IPv4 address in browsers
        && last_label.starts_with(|first: char| first.is_ascii_lowercase());
    if is_domain {
        Ok(Domain(name))
    } else {
        Err(DomainError::NotDomain(name))
    }
}

/// Checks a part of a host name (RFC 1123).
fn is_label(text: &str) -> bool {
    (1..=63).contains(&text.len())
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .chars()
            .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '-')
}

#[cfg(test)]
mod tests {
    mod parse;
}
