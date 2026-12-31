use std::{
    io,
    net::{IpAddr, Ipv4Addr, UdpSocket},
};

use super::{
    InstallError,
    terminal::{ask_for_address, can_ask},
};
use crate::public_ip::is_public;

/// Address from a range for documentation (RFC 5737), which the server reaches through its default
/// route.
const OUTSIDE_ADDRESS: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 9);

const WHERE_TO_FIND: &str = "It's in your provider's control panel, or in your router at home.";

#[derive(Debug, PartialEq)]
enum Choice {
    Use(Ipv4Addr),
    Ask,
    AskAgain { old: Ipv4Addr, new: Ipv4Addr },
}

/// Finds the server's public address without sending anything. Asks for the address if the server
/// is behind NAT or has a new address.
pub(super) fn find_server_address(
    public_ip: Option<Ipv4Addr>,
    saved: Option<&str>,
) -> Result<Ipv4Addr, InstallError> {
    let (explanation, new_address) =
        match choose(public_ip, saved, find_own_address(), is_own_address) {
            Choice::Use(address) => return Ok(address),
            Choice::Ask => (WHERE_TO_FIND.to_owned(), None),
            Choice::AskAgain { old, new } => (
                format!("The saved address '{old}' isn't one of this server's addresses."),
                Some(new),
            ),
        };

    if !can_ask() {
        let message = "can't ask for the server's public IPv4 address without a terminal, add \
                       '--public-ip <ADDRESS>'";
        return Err(io::Error::other(message).into());
    }
    ask_for_address(&explanation, new_address)
}

fn choose(
    public_ip: Option<Ipv4Addr>,
    saved: Option<&str>,
    own: Option<Ipv4Addr>,
    is_own: impl Fn(Ipv4Addr) -> bool,
) -> Choice {
    if let Some(address) = public_ip {
        return Choice::Use(address);
    }

    let saved = saved.and_then(read_address);
    let own = own.filter(|address| is_public(*address));
    match (saved, own) {
        (Some(old), Some(new)) if !is_own(old) => Choice::AskAgain { old, new },
        (Some(address), _) | (None, Some(address)) => Choice::Use(address),
        (None, None) => Choice::Ask,
    }
}

/// Reads the value of `JACKTV_PUBLIC_IP`. Returns `None` if it isn't a public address.
pub(super) fn read_address(value: &str) -> Option<Ipv4Addr> {
    let value = value.trim();
    // only removes a pair of quotes because systemd reads the next line too if 1 is missing
    let address = ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value);

    address.parse().ok().filter(|address| is_public(*address))
}

/// Returns the address that the server uses for connections to the internet.
fn find_own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // only picks the route because `connect` doesn't send anything over UDP
    socket.connect(OUTSIDE_ADDRESS).ok()?;

    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    }
}

fn is_own_address(address: Ipv4Addr) -> bool {
    // Linux only binds a socket to an address of the server
    UdpSocket::bind((address, 0)).is_ok()
}

#[cfg(test)]
mod tests {
    mod choice;
}
